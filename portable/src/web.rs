use crate::service::{Service, Token};
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
#[derive(Default)]
pub struct EmbeddedService(Service);

#[wasm_bindgen]
impl EmbeddedService {
    #[wasm_bindgen(constructor)]
    pub fn new() -> EmbeddedService {
        Self::default()
    }

    pub fn begin(
        &mut self,
        method: &str,
        path: &str,
        body: &[u8],
        now_ms: f64,
        content_type: &str,
    ) -> String {
        serde_json::to_string(
            &self
                .0
                .request(method, path, body, now_ms, true, content_type),
        )
        .expect("serializable response")
    }

    pub fn finish(&mut self, token: &str, now_ms: f64, cancelled: bool) -> Result<(), JsError> {
        let token: Token = serde_json::from_str(token)?;
        self.0.finish(token, now_ms, cancelled);
        Ok(())
    }
}
