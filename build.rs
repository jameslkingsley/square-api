use std::{env, fs, path::PathBuf};

use openapiv3::OpenAPI;
use progenitor::Generator;
use serde_json::{Value, json};

fn main() {
    let spec_path = PathBuf::from("api.json");
    println!("cargo:rerun-if-changed={}", spec_path.display());

    let raw = fs::read_to_string(&spec_path).expect("failed to read api.json");
    let mut json: Value = serde_json::from_str(&raw).expect("failed to parse api.json as JSON");

    let _ = normalize_square_schema(&mut json);

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR is not set"));
    let normalized_spec_path = out_dir.join("api.normalized.json");
    fs::write(
        &normalized_spec_path,
        serde_json::to_vec_pretty(&json).expect("failed to serialize normalized schema"),
    )
    .expect("failed to write normalized schema");

    // if normalization.fix_count > 0 {
    //     println!(
    //         "cargo:warning=normalized {} Square schema issue(s) before code generation",
    //         normalization.fix_count
    //     );
    // }
    // for operation in normalization.skipped_operations {
    //     println!(
    //         "cargo:warning=skipped unsupported multipart operation during code generation: {operation}"
    //     );
    // }

    // let src = "../sample_openapi/keeper.json";
    // println!("cargo:rerun-if-changed={}", src);
    // let file = std::fs::File::open(src).unwrap();
    // let spec = serde_json::from_reader(file).unwrap();
    // let mut binding = GenerationSettings::default();
    // let settings = binding.with_interface(InterfaceStyle::Builder);
    // let mut generator = progenitor::Generator::new(&settings);
    // let tokens = generator.generate_tokens(&spec).unwrap();
    // let ast = syn::parse2(tokens).unwrap();
    // let content = prettyplease::unparse(&ast);

    // let mut out_file = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).to_path_buf();
    // out_file.push("codegen.rs");

    // std::fs::write(out_file, content).unwrap();

    let spec: OpenAPI =
        serde_json::from_value(json).expect("failed to deserialize normalized schema");

    let mut generator = Generator::default();

    let tokens = generator
        .generate_tokens(&spec)
        .expect("failed to generate client from normalized schema");
    let ast = syn::parse2(tokens).expect("failed to parse generated tokens");
    let content = prettyplease::unparse(&ast);

    fs::write(out_dir.join("codegen.rs"), content).expect("failed to write generated Rust code");
}

fn normalize_square_schema(root: &mut Value) -> NormalizationResult {
    let mut result = NormalizationResult::default();
    normalize_security_scope_lists(root, &mut result.fix_count);
    normalize_webhook_extension_scopes(root, &mut result.fix_count);
    insert_missing_catalog_modifier_toggle_override_type(root, &mut result.fix_count);
    repair_missing_path_parameters(root, &mut result.fix_count);
    strip_unsupported_multipart_operations(root, &mut result.skipped_operations);
    result
}

#[derive(Default)]
struct NormalizationResult {
    fix_count: usize,
    skipped_operations: Vec<String>,
}

fn normalize_security_scope_lists(value: &mut Value, fixes: &mut usize) {
    match value {
        Value::Object(object) => {
            if let Some(security) = object.get_mut("security") {
                normalize_security_requirements(security, fixes);
            }

            for child in object.values_mut() {
                normalize_security_scope_lists(child, fixes);
            }
        }
        Value::Array(items) => {
            for item in items {
                normalize_security_scope_lists(item, fixes);
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
    }
}

fn normalize_security_requirements(value: &mut Value, fixes: &mut usize) {
    let Some(requirements) = value.as_array_mut() else {
        return;
    };

    for requirement in requirements {
        let Some(schemes) = requirement.as_object_mut() else {
            continue;
        };

        for scopes in schemes.values_mut() {
            if scopes.is_null() {
                *scopes = Value::Array(Vec::new());
                *fixes += 1;
            }
        }
    }
}

fn normalize_webhook_extension_scopes(value: &mut Value, fixes: &mut usize) {
    match value {
        Value::Object(object) => {
            if let Some(webhook) = object.get_mut("x-webhook") {
                normalize_webhook_scopes_object(webhook, fixes);
            }

            for child in object.values_mut() {
                normalize_webhook_extension_scopes(child, fixes);
            }
        }
        Value::Array(items) => {
            for item in items {
                normalize_webhook_extension_scopes(item, fixes);
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
    }
}

fn normalize_webhook_scopes_object(value: &mut Value, fixes: &mut usize) {
    let Some(object) = value.as_object_mut() else {
        return;
    };

    match object.get_mut("scopes") {
        Some(Value::Null) => {
            object.insert("scopes".to_string(), Value::Array(Vec::new()));
            *fixes += 1;
        }
        Some(_) | None => {}
    }
}

fn insert_missing_catalog_modifier_toggle_override_type(root: &mut Value, fixes: &mut usize) {
    let Some(schemas) = root
        .get_mut("components")
        .and_then(Value::as_object_mut)
        .and_then(|components| components.get_mut("schemas"))
        .and_then(Value::as_object_mut)
    else {
        return;
    };

    if schemas.contains_key("CatalogModifierToggleOverrideType") {
        return;
    }

    schemas.insert(
        "CatalogModifierToggleOverrideType".to_string(),
        json!({
            "type": "string",
            "enum": ["YES", "NO", "NOT_SET"],
            "x-enum-elements": [
                {
                    "name": "YES",
                    "description": "Overrides the underlying modifier setting with an enabled value."
                },
                {
                    "name": "NO",
                    "description": "Overrides the underlying modifier setting with a disabled value."
                },
                {
                    "name": "NOT_SET",
                    "description": "Leaves the underlying modifier setting unchanged."
                }
            ],
            "description": "Overrides a catalog modifier setting for a specific item or modifier.",
            "x-release-status": "BETA"
        }),
    );
    *fixes += 1;
}

fn repair_missing_path_parameters(root: &mut Value, fixes: &mut usize) {
    let Some(paths) = root.get_mut("paths").and_then(Value::as_object_mut) else {
        return;
    };

    for (path_name, path_item) in paths {
        let placeholders = extract_path_placeholders(path_name);
        if placeholders.is_empty() {
            continue;
        }

        let Some(path_object) = path_item.as_object_mut() else {
            continue;
        };

        let mut definitions = serde_json::Map::new();

        if let Some(parameters) = path_object.get("parameters").and_then(Value::as_array) {
            collect_path_parameter_definitions(parameters, &mut definitions);
        }

        for operation in path_object.values() {
            let Some(operation) = operation.as_object() else {
                continue;
            };
            if let Some(parameters) = operation.get("parameters").and_then(Value::as_array) {
                collect_path_parameter_definitions(parameters, &mut definitions);
            }
        }

        for operation_name in [
            "get", "put", "post", "delete", "options", "head", "patch", "trace",
        ] {
            let Some(operation) = path_object
                .get_mut(operation_name)
                .and_then(Value::as_object_mut)
            else {
                continue;
            };

            let parameters = operation
                .entry("parameters")
                .or_insert_with(|| Value::Array(Vec::new()));
            let Some(parameters) = parameters.as_array_mut() else {
                continue;
            };

            for placeholder in &placeholders {
                let already_present = parameters.iter().any(|parameter| {
                    parameter
                        .as_object()
                        .and_then(|parameter| parameter.get("in").and_then(Value::as_str))
                        == Some("path")
                        && parameter
                            .as_object()
                            .and_then(|parameter| parameter.get("name").and_then(Value::as_str))
                            == Some(placeholder.as_str())
                });

                if already_present {
                    continue;
                }

                let Some(definition) = definitions.get(placeholder).cloned() else {
                    continue;
                };

                parameters.push(definition);
                *fixes += 1;
            }
        }
    }
}

fn extract_path_placeholders(path: &str) -> Vec<String> {
    let mut placeholders = Vec::new();
    let mut chars = path.chars().peekable();

    while let Some(ch) = chars.next() {
        if ch != '{' {
            continue;
        }

        let mut name = String::new();
        while let Some(&next) = chars.peek() {
            chars.next();
            if next == '}' {
                if !name.is_empty() {
                    placeholders.push(name);
                }
                break;
            }
            name.push(next);
        }
    }

    placeholders
}

fn collect_path_parameter_definitions(
    parameters: &[Value],
    definitions: &mut serde_json::Map<String, Value>,
) {
    for parameter in parameters {
        let Some(parameter) = parameter.as_object() else {
            continue;
        };

        let Some("path") = parameter.get("in").and_then(Value::as_str) else {
            continue;
        };

        let Some(name) = parameter.get("name").and_then(Value::as_str) else {
            continue;
        };

        definitions
            .entry(name.to_string())
            .or_insert_with(|| Value::Object(parameter.clone()));
    }
}

fn strip_unsupported_multipart_operations(root: &mut Value, skipped_operations: &mut Vec<String>) {
    let Some(paths) = root.get_mut("paths").and_then(Value::as_object_mut) else {
        return;
    };

    let path_names: Vec<String> = paths.keys().cloned().collect();

    for path_name in path_names {
        let Some(path_item) = paths.get_mut(&path_name).and_then(Value::as_object_mut) else {
            continue;
        };

        let operation_names: Vec<String> = path_item.keys().cloned().collect();
        let mut operations_to_remove = Vec::new();

        for operation_name in operation_names {
            let Some(operation) = path_item
                .get_mut(&operation_name)
                .and_then(Value::as_object_mut)
            else {
                continue;
            };

            let Some(content) = operation
                .get_mut("requestBody")
                .and_then(Value::as_object_mut)
                .and_then(|request_body| request_body.get_mut("content"))
                .and_then(Value::as_object_mut)
            else {
                continue;
            };

            if !content.contains_key("multipart/form-data") {
                continue;
            }

            if content.len() == 1 {
                operations_to_remove.push(operation_name.clone());
                skipped_operations.push(
                    operation
                        .get("operationId")
                        .and_then(Value::as_str)
                        .map(ToOwned::to_owned)
                        .unwrap_or_else(|| format!("{operation_name} {path_name}")),
                );
            } else {
                content.remove("multipart/form-data");
            }
        }

        for operation_name in operations_to_remove {
            path_item.remove(&operation_name);
        }
    }
}
