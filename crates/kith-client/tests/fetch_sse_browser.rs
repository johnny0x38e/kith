#![cfg(target_arch = "wasm32")]

use futures::StreamExt;
use kith_client::{ClientError, Endpoint, FetchSse, Transport};
use kith_protocol::command::ClientCommand;
use kith_protocol::event::{AgentEvent, EventEnvelope, ItemDelta};
use kith_protocol::ids::{ItemId, SessionId};
use wasm_bindgen::prelude::*;
use wasm_bindgen_test::*;

wasm_bindgen_test_configure!(run_in_browser);

#[wasm_bindgen(inline_js = r#"
let originalFetch;
let requests = [];
let aborted = false;
export function setup(payload) {
    originalFetch = window.fetch;
    requests = [];
    aborted = false;
    window.fetch = async request => {
        requests.push({url: request.url, method: request.method,
            authorization: request.headers.get('Authorization'),
            lastEventId: request.headers.get('Last-Event-ID'),
            accept: request.headers.get('Accept'),
            contentType: request.headers.get('Content-Type'),
            body: request.method === 'POST' ? await request.text() : ''});
        if (request.url.endsWith('/missing/events')) {
            return new Response('{"error":{"message":"missing"}}', {status: 404});
        }
        if (!request.url.endsWith('/events')) return new Response('{}', {status: 200});
        request.signal.addEventListener('abort', () => { aborted = true; });
        const bytes = new TextEncoder().encode(payload);
        return new Response(new ReadableStream({start(controller) {
            for (const byte of bytes) controller.enqueue(new Uint8Array([byte]));
        }}), {status: 200});
    };
}
export function request_data() { return JSON.stringify(requests); }
export function was_aborted() { return aborted; }
export function restore() { window.fetch = originalFetch; }
"#)]
extern "C" {
    fn setup(payload: &str);
    fn request_data() -> String;
    fn was_aborted() -> bool;
    fn restore();
}

#[wasm_bindgen_test(async)]
async fn sends_commands_and_streams_browser_events() {
    let event = EventEnvelope {
        session_id: SessionId::new("s1"),
        seq: 42,
        ts: 1234,
        event: AgentEvent::ItemDelta {
            item_id: ItemId::new("item-1"), delta: ItemDelta::Text { text: "你好".into() }
        },
    };
    let payload = format!(
        "id: 42\ndata: {}\n\nevent: resync\ndata: {{\"skipped\":7}}\n\n",
        serde_json::to_string(&event).unwrap()
    );
    setup(&payload);
    let transport = FetchSse::new(Endpoint {
        base_url: web_sys::window().unwrap().location().origin().unwrap(),
        token: Some("test-token".into()),
    });
    let session = SessionId::new("s1");
    transport.send(ClientCommand::SendMessage { session_id: session.clone(), text: "hello".into() }).await.unwrap();
    let mut stream = transport.subscribe(&session, Some(41)).await.unwrap();
    assert_eq!(stream.next().await.unwrap().unwrap(), event);
    assert!(matches!(stream.next().await.unwrap(), Err(ClientError::ResyncRequired { skipped: 7 })));
    drop(stream);
    assert!(was_aborted());
    assert!(
        matches!(transport.subscribe(&SessionId::new("missing"), None).await, Err(ClientError::NotFound(message)) if message == "missing")
    );
    let requests: serde_json::Value = serde_json::from_str(&request_data()).unwrap();
    assert_eq!(requests[0]["method"], "POST");
    assert_eq!(requests[0]["authorization"], "Bearer test-token");
    assert_eq!(requests[0]["contentType"], "application/json");
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(requests[0]["body"].as_str().unwrap()).unwrap(),
        serde_json::json!({"text":"hello"})
    );
    assert_eq!(requests[1]["lastEventId"], "41");
    assert_eq!(requests[1]["accept"], "text/event-stream");
    restore();
}
