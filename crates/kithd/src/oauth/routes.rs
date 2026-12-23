use super::{AUTH, Account, Registration, flow::Attempt, load, lock, proxy, save, sign_out};
use crate::routes::{ApiError, AppState};
use axum::{Json, extract::State};
use kith_protocol::provider::LoginStart;
use std::{path::PathBuf, sync::Arc};
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

#[derive(Clone, Default)]
pub(crate) struct LoginSlot(Arc<Mutex<Option<Pending>>>);

struct Pending {
    id: String,
    cancel: CancellationToken,
    task: Option<tokio::task::JoinHandle<anyhow::Result<Account>>>,
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.cancel.cancel();
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

fn home(state: &AppState) -> Result<PathBuf, ApiError> {
    state.sessions.home().ok_or_else(|| ApiError::BadRequest("provider settings unavailable".into()))
}

fn error(err: impl std::fmt::Display) -> ApiError {
    ApiError::BadRequest(err.to_string())
}

fn reload(state: &AppState) -> Result<(), ApiError> {
    let home = home(state)?;
    crate::with_config_lock(&home, || {
        let registry = crate::load_provider_registry(&home).map_err(error)?;
        state.sessions.set_providers(registry);
        Ok(())
    })
}

pub(crate) async fn begin(State(state): State<AppState>) -> Result<Json<LoginStart>, ApiError> {
    let path = home(&state)?;
    let _guard = lock(&path).await.map_err(error)?;
    let account = match load(&path).map_err(error)? {
        Some(account) => account,
        None => {
            let account = Account {
                registration: Registration::new(),
                email: None,
                tokens: None,
                models: Vec::new(),
                use_plan: false,
            };
            save(&path, &account).map_err(error)?;
            account
        }
    };
    if account.tokens.is_some() {
        return Err(error("sign out before signing in again"));
    }
    let (attempt, url) = Attempt::begin(&account.registration).await.map_err(error)?;
    let id = uuid::Uuid::new_v4().to_string();
    let port = attempt.port().map_err(error)?;
    let cancel = CancellationToken::new();
    let task_cancel = cancel.clone();
    let http = proxy::client(&path, false).map_err(error)?;
    let task =
        tokio::spawn(
            async move { attempt.complete(&account.registration, &super::flow::OPENAI, &http, task_cancel).await },
        );
    let mut slot = state.login.0.lock().await;
    *slot = Some(Pending { id: id.clone(), cancel, task: Some(task) });
    Ok(Json(LoginStart { id, url, port }))
}

pub(crate) async fn finish(State(state): State<AppState>, Json(id): Json<String>) -> Result<Json<bool>, ApiError> {
    let path = home(&state)?;
    // Take the JoinHandle and release the slot lock before awaiting the browser callback so a
    // retry (`begin`) or `logout` can cancel this attempt instead of blocking until timeout.
    let task = {
        let mut slot = state.login.0.lock().await;
        let Some(pending) = slot.as_mut().filter(|pending| pending.id == id) else {
            return Err(error("unknown sign-in attempt"));
        };
        pending.task.take().ok_or_else(|| error("sign-in already in progress"))?
    };
    let outcome = task.await;
    {
        let mut slot = state.login.0.lock().await;
        if slot.as_ref().is_some_and(|pending| pending.id == id) {
            slot.take();
        }
    }
    let account = outcome.map_err(|_| error("sign-in stopped"))?.map_err(error)?;
    let _guard = lock(&path).await.map_err(error)?;
    let first = load(&path).map_err(error)?.is_none_or(|a| a.registration.client_id.is_none());
    save(&path, &account).map_err(error)?;
    reload(&state)?;
    Ok(Json(first))
}

pub(crate) async fn logout(State(state): State<AppState>) -> Result<Json<bool>, ApiError> {
    {
        let mut slot = state.login.0.lock().await;
        slot.take();
    }
    let path = home(&state)?;
    let url = format!("{AUTH}/api/accounts/oauth/revoke");
    let confirmed = match proxy::client(&path, false) {
        Ok(http) => sign_out(&path, &http, &url).await,
        // Do not bypass a broken proxy configuration, but still remove local credentials.
        Err(_) => super::sign_out_inner(&path, None, &url).await,
    }
    .map_err(error)?;
    reload(&state)?;
    Ok(Json(confirmed))
}
