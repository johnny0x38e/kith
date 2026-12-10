#![cfg(target_arch = "wasm32")]

use futures::StreamExt;
use kith_client::{ClientError, CreateSessionOpts, Endpoint, FetchSse, Transport};
use kith_protocol::command::ClientCommand;
use kith_protocol::event::{AgentEvent, EventEnvelope, ItemDelta};
use kith_protocol::ids::{ItemId, ProjectId, QuestionId, SessionId};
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
            credentials: request.credentials,
            lastEventId: request.headers.get('Last-Event-ID'),
            accept: request.headers.get('Accept'),
            contentType: request.headers.get('Content-Type'),
            body: request.method === 'POST' ? await request.text() : ''});
        if (request.url.endsWith('/missing/events')) {
            return new Response('{"error":{"message":"missing"}}', {status: 404});
        }
const path = new URL(request.url).pathname;
        const session = {id:'s1', project_id:'p1', cwd:null, model:null,
            permission_mode:'manual', status:'idle', created_at:1};
        if (path === '/v1/sessions' && request.method === 'POST')
            return new Response(JSON.stringify(session));
        if (path === '/v1/sessions' && request.method === 'GET')
            return new Response(JSON.stringify({sessions:[{...session,title:null,last_event_seq:2,updated_at:1}]}));
        if (path === '/v1/sessions/s1' && request.method === 'GET')
            return new Response(JSON.stringify({...session,title:null,leaf_entry_id:null,last_event_seq:2,messages:[],pending_permissions:[],pending_questions:[]}));
        if (path === '/v1/sessions/s1/interrupt' && request.method === 'POST')
            return new Response(JSON.stringify({session_id:'s1',interrupted:true}));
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
    assert_eq!(requests[0]["credentials"], "include");
    assert_eq!(requests[0]["authorization"], "Bearer test-token");
    assert_eq!(requests[0]["contentType"], "application/json");
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(requests[0]["body"].as_str().unwrap()).unwrap(),
        serde_json::json!({"text":"hello"})
    );
    assert_eq!(requests[1]["lastEventId"], "41");
    assert_eq!(requests[1]["accept"], "text/event-stream");
    let created = transport.create_session(CreateSessionOpts::default()).await.unwrap();
    assert_eq!(created.id, session);
    let sessions = transport.list_sessions(Some(&ProjectId::new("p 1&")), Some(50)).await.unwrap();
    assert_eq!(sessions[0].id, session);
    let snapshot = transport.get_session(&session).await.unwrap();
    assert_eq!(snapshot.last_event_seq, 2);
    transport.answer_question(&session, &QuestionId::new("q1"), "Rust").await.unwrap();
    let interrupted = transport.interrupt(&session).await.unwrap();
    assert!(interrupted.interrupted);
    let requests: serde_json::Value = serde_json::from_str(&request_data()).unwrap();
    assert!(requests[4]["url"].as_str().unwrap().ends_with("?project_id=p+1%26&limit=50"));
    assert!(requests[6]["url"].as_str().unwrap().ends_with("/v1/sessions/s1/questions/q1"));
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(requests[6]["body"].as_str().unwrap()).unwrap(),
        serde_json::json!({"answer":"Rust"})
    );
    assert!(requests[7]["url"].as_str().unwrap().ends_with("/v1/sessions/s1/interrupt"));
    let cookie_client = FetchSse::new(Endpoint { base_url: transport.endpoint().base_url.clone(), token: None });
    cookie_client.logout().await.unwrap();
    let requests: serde_json::Value = serde_json::from_str(&request_data()).unwrap();
    let logout = requests.as_array().unwrap().last().unwrap();
    assert_eq!(logout["method"], "DELETE");
    assert_eq!(logout["credentials"], "include");
    assert!(logout["authorization"].is_null());
    restore();
}
