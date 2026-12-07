//! Serve this component on a host that reuses the same instance across requests.
use crate::{Reply, service::Service};
use std::{
    cell::RefCell,
    io::{Read, Write},
    time::Duration,
};
use wasip2::http::types::{
    Fields, IncomingRequest, Method, OutgoingBody, OutgoingResponse, ResponseOutparam,
};

thread_local! { static STATE: RefCell<Service> = RefCell::new(Service::default()); }
wasip2::http::proxy::export!(Handler);
struct Handler;

fn now_ms() -> f64 {
    wasip2::clocks::monotonic_clock::now() as f64 / 1_000_000.0
}

impl wasip2::exports::http::incoming_handler::Guest for Handler {
    fn handle(req: IncomingRequest, out: ResponseOutparam) {
        let method = match req.method() {
            Method::Get => "GET",
            Method::Post => "POST",
            Method::Delete => "DELETE",
            _ => "OTHER",
        };
        let path = req.path_with_query().unwrap_or_default();
        let path = path.split('?').next().unwrap_or("");
        let headers = req.headers().get("content-type");
        let content_type = match headers.as_slice() {
            [value] => std::str::from_utf8(value).unwrap_or(""),
            _ => "",
        };
        let mut bytes = Vec::new();
        if method == "POST" {
            let body = req.consume().expect("incoming body available once");
            let stream = body.stream().expect("incoming stream available once");
            let result = stream.take(8193).read_to_end(&mut bytes);
            if result.is_err() {
                respond(
                    out,
                    Reply::json(
                        400,
                        serde_json::json!({"simulated":false,"error":{"message":"could not read request"}}),
                    ),
                );
                return;
            }
        }
        let action = STATE
            .with_borrow_mut(|s| s.request(method, path, &bytes, now_ms(), false, content_type));
        if action.delay_ms > 0 {
            std::thread::sleep(Duration::from_millis(action.delay_ms));
        }
        if let Some(token) = action.token {
            STATE.with_borrow_mut(|s| s.finish(token, now_ms(), false));
        }
        respond(
            out,
            action.reply.expect("WASI admits complete response steps"),
        );
    }
}

fn respond(out: ResponseOutparam, reply: Reply) {
    let list = reply
        .headers
        .into_iter()
        .map(|(k, v)| (k, v.into_bytes()))
        .collect::<Vec<_>>();
    let resp = OutgoingResponse::new(Fields::from_list(&list).expect("validated response headers"));
    resp.set_status_code(reply.status)
        .expect("validated response status");
    let body = resp.body().expect("outgoing body available once");
    ResponseOutparam::set(out, Ok(resp));
    let Ok(mut stream) = body.write() else { return };
    if stream.write_all(reply.body.as_bytes()).is_err() || stream.flush().is_err() {
        return;
    }
    drop(stream);
    let _ = OutgoingBody::finish(body, None);
}
