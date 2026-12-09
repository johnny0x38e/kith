//! Browser HTTP and streaming SSE transport.

use std::collections::VecDeque;

use async_trait::async_trait;
use futures::stream::{self, LocalBoxStream};
use js_sys::{Reflect, Uint8Array};
use kith_protocol::command::ClientCommand;
use kith_protocol::event::EventEnvelope;
use kith_protocol::ids::SessionId;
use serde_json::Value;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{AbortController, ReadableStreamDefaultReader, Request, RequestInit, Response};

use crate::http_command::command_request;
use crate::sse::{SseDecoder, decode_envelope};
use crate::{ClientError, Endpoint, Transport};

/// Browser transport using fetch and a streaming response body.
#[derive(Clone)]
pub struct FetchSse {
    endpoint: Endpoint,
}

fn js_error(error: JsValue) -> ClientError {
    ClientError::Transport(error.as_string().unwrap_or_else(|| format!("{error:?}")))
}

impl FetchSse {
    pub fn new(endpoint: Endpoint) -> Self {
        Self { endpoint }
    }

    pub fn endpoint(&self) -> &Endpoint {
        &self.endpoint
    }

    async fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
        after_seq: Option<u64>,
        signal: Option<&web_sys::AbortSignal>,
    ) -> Result<Response, ClientError> {
        let init = RequestInit::new();
        init.set_method(method);
        if let Some(signal) = signal {
            init.set_signal(Some(signal));
        }
        let body_text = body.map(|value| value.to_string());
        if let Some(body) = &body_text {
            init.set_body(&JsValue::from_str(body));
        }
        let base = self.endpoint.base_url.trim_end_matches('/');
        let request = Request::new_with_str_and_init(&format!("{base}{path}"), &init).map_err(js_error)?;
        if body_text.is_some() {
            request.headers().set("Content-Type", "application/json").map_err(js_error)?;
        }
        if let Some(token) = self.endpoint.token.as_deref().filter(|token| !token.is_empty()) {
            request.headers().set("Authorization", &format!("Bearer {token}")).map_err(js_error)?;
        }
        if path.ends_with("/events") {
            request.headers().set("Accept", "text/event-stream").map_err(js_error)?;
            if let Some(seq) = after_seq {
                request.headers().set("Last-Event-ID", &seq.to_string()).map_err(js_error)?;
            }
        }
        let window = web_sys::window().ok_or_else(|| ClientError::Transport("window is unavailable".into()))?;
        let response = JsFuture::from(window.fetch_with_request(&request)).await.map_err(js_error)?;
        let response: Response = response.dyn_into().map_err(js_error)?;
        if response.ok() {
            return Ok(response);
        }
        let status = response.status();
        let body = match response.text() {
            Ok(text) => JsFuture::from(text).await.ok().and_then(|text| text.as_string()).unwrap_or_default(),
            Err(_) => String::new(),
        };
        let message = serde_json::from_str::<Value>(&body)
            .ok()
            .and_then(|v| v.get("error").and_then(|e| e.get("message")).and_then(Value::as_str).map(str::to_owned))
            .unwrap_or_else(|| if body.is_empty() { status.to_string() } else { body });
        Err(match status {
            401 => ClientError::Unauthorized,
            403 => ClientError::Forbidden(message),
            404 => ClientError::NotFound(message),
            _ => ClientError::Server(format!("HTTP {status}: {message}")),
        })
    }
}

struct Subscription {
    reader: ReadableStreamDefaultReader,
    controller: AbortController,
    decoder: SseDecoder,
    pending: VecDeque<Result<EventEnvelope, ClientError>>,
    finished: bool,
}

impl Drop for Subscription {
    fn drop(&mut self) {
        self.controller.abort();
    }
}

#[async_trait(?Send)]
impl Transport for FetchSse {
    async fn send(&self, command: ClientCommand) -> Result<(), ClientError> {
        let (method, path, body) = command_request(command)?;
        self.request(method, &path, body, None, None).await?;
        Ok(())
    }

    async fn subscribe(
        &self,
        session: &SessionId,
        after_seq: Option<u64>,
    ) -> Result<LocalBoxStream<'static, Result<EventEnvelope, ClientError>>, ClientError> {
        let controller = AbortController::new().map_err(js_error)?;
        let response = self
            .request("GET", &format!("/v1/sessions/{session}/events"), None, after_seq, Some(&controller.signal()))
            .await?;
        let body = response.body().ok_or_else(|| ClientError::Transport("response body is unavailable".into()))?;
        let reader =
            body.get_reader().dyn_into::<ReadableStreamDefaultReader>().map_err(|error| js_error(error.into()))?;
        let state =
            Subscription { reader, controller, decoder: SseDecoder::new(), pending: VecDeque::new(), finished: false };
        Ok(Box::pin(stream::unfold(state, |mut state| async move {
            loop {
                if let Some(event) = state.pending.pop_front() {
                    return Some((event, state));
                }
                if state.finished {
                    return None;
                }
                match JsFuture::from(state.reader.read()).await {
                    Ok(result) => {
                        let done = Reflect::get(&result, &JsValue::from_str("done"))
                            .ok()
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false);
                        if done {
                            state.finished = true;
                            state.pending.extend(state.decoder.finish().into_iter().map(decode_envelope));
                        } else {
                            match Reflect::get(&result, &JsValue::from_str("value")) {
                                Ok(value) if value.is_instance_of::<Uint8Array>() => {
                                    let bytes = Uint8Array::new(&value).to_vec();
                                    state.pending.extend(state.decoder.push(&bytes).into_iter().map(decode_envelope));
                                }
                                Ok(_) => {
                                    state.finished = true;
                                    state
                                        .pending
                                        .push_back(Err(ClientError::Transport("invalid fetch stream chunk".into())));
                                }
                                Err(error) => {
                                    state.finished = true;
                                    state.pending.push_back(Err(js_error(error)));
                                }
                            }
                        }
                    }
                    Err(error) => {
                        state.finished = true;
                        state.pending.push_back(Err(js_error(error)));
                    }
                }
            }
        })))
    }
}
