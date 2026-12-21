//! What a page keeps between visits: blobs by name, in the browser's Cache Storage (`caches`), which a page of the
//! same origin reads on its next visit. The browser may clear it, and has none outside a secure context (a page
//! served over plain HTTP from a host other than `localhost`): there nothing is kept and nothing is read.

use elg_core::log_warning;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use web_sys::{Cache, Response};

/// The name of the browser's cache that holds them.
const STORE: &str = "elegance";

/// The address that the blob `name` is kept under, beside the page.
fn address(name: &str) -> String {
    format!("elegance-kept/{name}")
}

async fn store() -> Option<Cache> {
    let caches = web_sys::window()?.caches().ok()?;

    JsFuture::from(caches.open(STORE))
        .await
        .ok()?
        .dyn_into()
        .ok()
}

/// The blob that a visit kept as `name`, or none.
pub async fn read_kept(name: &str) -> Option<Vec<u8>> {
    let store = store().await?;
    let found = JsFuture::from(store.match_with_str(&address(name)))
        .await
        .ok()?;
    let response: Response = found.dyn_into().ok()?;
    let buffer = JsFuture::from(response.array_buffer().ok()?).await.ok()?;

    Some(js_sys::Uint8Array::new(&buffer).to_vec())
}

/// Keeps `bytes` as `name` for the next visit, in place of what was kept before. Done when the browser has done it.
pub fn keep(name: &str, mut bytes: Vec<u8>) {
    let address = address(name);

    wasm_bindgen_futures::spawn_local(async move {
        let Some(store) = store().await else {
            return;
        };
        let Ok(response) = Response::new_with_opt_u8_array(Some(&mut bytes)) else {
            return;
        };

        if JsFuture::from(store.put_with_str(&address, &response))
            .await
            .is_err()
        {
            log_warning(&format!("storage: the browser did not keep \"{address}\""));
        }
    });
}
