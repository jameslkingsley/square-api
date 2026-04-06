# `square-api`

Rust client bindings generated from the Square OpenAPI schema in [`api.json`](./api.json).

The client is generated at build time by [`build.rs`](./build.rs), which applies a few idempotent fixups before running Progenitor.

## Quick Usage

```rust
use reqwest::header::{HeaderMap, HeaderName, HeaderValue, AUTHORIZATION};
use square_api::Client;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut headers = HeaderMap::new();
    headers.insert(
        AUTHORIZATION,
        HeaderValue::from_str("Bearer YOUR_ACCESS_TOKEN")?,
    );
    headers.insert(
        HeaderName::from_static("square-version"),
        HeaderValue::from_static("2025-10-16"),
    );

    let http = reqwest::Client::builder().default_headers(headers).build()?;
    let client = Client::new_with_client("https://connect.squareup.com", http);

    let response = client.list_locations().await?;
    let body = response.into_inner();

    println!("{:#?}", body.locations);
    Ok(())
}
```

Use `https://connect.squareupsandbox.com` for Sandbox.

## Caveats

- Authentication is not injected automatically. Set `Authorization` on the `reqwest::Client` you pass to `Client::new_with_client`.
- The generated client does not currently apply Square's `x-additional-headers` extension. In practice, set `Square-Version` yourself.
- Progenitor currently emits a generic `api-version: 2.0` header from the OpenAPI `info.version` field. That comes from the generator, not Square's real versioning scheme.
- `build.rs` currently fixes these schema issues before generation:
  - `security` scope lists set to `null`
  - `x-webhook.scopes: null`
  - missing `CatalogModifierToggleOverrideType`
  - missing `vendor_id` path parameter on `PUT /v2/vendors/{vendor_id}`
- These multipart-only operations are skipped during generation because Progenitor `0.13` does not support `multipart/form-data` request bodies:
  - `CreateCatalogImage`
  - `UpdateCatalogImage`
  - `CreateDisputeEvidenceFile`
  - `CreateInvoiceAttachment`

## Regeneration

`cargo build`, `cargo check`, and `cargo test` regenerate the client automatically when `api.json` changes.
