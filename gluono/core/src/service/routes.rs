//! The page's API under `/api`: the whole state document, the stream of
//! every document after it, and the actions. The first request of the page
//! starts the first refresh.

use std::convert::Infallible;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{DefaultBodyLimit, Extension, Path};
use axum::http::StatusCode;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use futures_core::Stream;
use serde::de::IgnoredAny;
use serde_json::json;
use tokio::sync::watch;
use tokio::time::{Instant, Sleep};

use crate::constants::{
    CONTROL_ACTION_BODY_MAX, CONTROL_ACTION_ROUTE, CONTROL_EVENTS_KEEP_ALIVE, CONTROL_EVENTS_PATH,
    CONTROL_STATE_PATH,
};
use crate::errors::{Refusal, RefusalCode};
use crate::service::actions::{ActionAnswer, run_action};
use crate::service::jobs::start_first_refresh;
use crate::service::server::ServiceContext;
use crate::service::state::ControlFailure;
use crate::service::state_store::ControlStore;

/// Returns the page's API routes.
pub(super) fn routes(store: Arc<ControlStore>) -> Router<Arc<ServiceContext>> {
    Router::new()
        .route(CONTROL_STATE_PATH, get(state))
        .route(CONTROL_EVENTS_PATH, get(events))
        .route(
            CONTROL_ACTION_ROUTE,
            post(action).layer(DefaultBodyLimit::max(CONTROL_ACTION_BODY_MAX)),
        )
        .layer(Extension(store))
}

/// Returns the HTTP status of a refusal of the page's API.
fn refusal_status(refusal: &Refusal) -> StatusCode {
    match refusal.code() {
        RefusalCode::ActionUnknown
        | RefusalCode::SiteUnknown
        | RefusalCode::SiteKindUnknown
        | RefusalCode::StorageUnknown
        | RefusalCode::StorageKindUnknown
        | RefusalCode::RepositoryUnknown => StatusCode::NOT_FOUND,
        RefusalCode::StorageUnreachable
        | RefusalCode::StorageRefused
        | RefusalCode::StorageAnswerInvalid
        | RefusalCode::DriveSignInExpired
        | RefusalCode::DriveQuotaExceeded
        | RefusalCode::DriveFolderMissing
        | RefusalCode::SiteUnreachable => StatusCode::BAD_GATEWAY,
        RefusalCode::ConfigFileFailed
        | RefusalCode::ServiceConfigUnreadable
        | RefusalCode::ProgramUnavailable
        | RefusalCode::GitFailed => StatusCode::INTERNAL_SERVER_ERROR,
        _ => StatusCode::UNPROCESSABLE_ENTITY,
    }
}

/// Returns a refusal as the page's API answers it: its status and
/// `{"code": ..., "parameters": {...}}`.
fn refusal_response(refusal: &Refusal) -> Response {
    let failure = ControlFailure::of(refusal);
    let body = json!({ "code": failure.code, "parameters": failure.parameters });
    (
        refusal_status(refusal),
        [(CONTENT_TYPE, "application/json")],
        body.to_string(),
    )
        .into_response()
}

/// Returns the last document, or the refusal of a configuration that was
/// never read.
fn document_response(store: &ControlStore) -> Response {
    match store.document() {
        Some(text) => (
            [(CONTENT_TYPE, "application/json")],
            text.as_ref().to_owned(),
        )
            .into_response(),
        None => refusal_response(&Refusal::service_config_unreadable()),
    }
}

/// Starts the first refresh at the first request of the page.
async fn on_request(store: &Arc<ControlStore>) {
    if store.is_first_request() {
        start_first_refresh(store).await;
    }
}

/// Returns the whole document.
async fn state(Extension(store): Extension<Arc<ControlStore>>) -> Response {
    on_request(&store).await;
    document_response(&store)
}

/// Returns the stream of the document: the current one at once, then one
/// event per change, and a comment line when nothing was sent for a while.
async fn events(Extension(store): Extension<Arc<ControlStore>>) -> Response {
    on_request(&store).await;
    let stream = StateEvents {
        receiver: Some(store.subscribe()),
        waiting: None,
        keep_alive: Box::pin(tokio::time::sleep(CONTROL_EVENTS_KEEP_ALIVE)),
        is_first: true,
    };
    (
        [
            (CONTENT_TYPE, "text/event-stream"),
            (CACHE_CONTROL, "no-cache"),
        ],
        Body::from_stream(stream),
    )
        .into_response()
}

/// Runs an action and returns the new document or the action's own answer,
/// or the action's refusal. A body that is no JSON is refused before the
/// action runs, and no value of it is kept.
async fn action(
    Extension(store): Extension<Arc<ControlStore>>,
    Path(action): Path<String>,
    body: Bytes,
) -> Response {
    let is_json = body.iter().all(u8::is_ascii_whitespace)
        || serde_json::from_slice::<IgnoredAny>(&body).is_ok();
    let ran = if is_json {
        run_action(&store, &action, &body).await
    } else {
        Err(Refusal::action_invalid(&action))
    };
    store.publish().await;
    match ran {
        Ok(ActionAnswer::Document) => document_response(&store),
        Ok(ActionAnswer::Own(text)) => ([(CONTENT_TYPE, "application/json")], text).into_response(),
        Err(refusal) => refusal_response(&refusal),
    }
}

/// The wait for the next document, with the receiver it gives back.
type NextDocument = Pin<Box<dyn Future<Output = (bool, watch::Receiver<Option<Arc<str>>>)> + Send>>;

/// The stream of the state document, as server-sent events.
struct StateEvents {
    receiver: Option<watch::Receiver<Option<Arc<str>>>>,
    waiting: Option<NextDocument>,
    keep_alive: Pin<Box<Sleep>>,
    is_first: bool,
}

impl StateEvents {
    /// Returns the event of a document, or `None` for the end of the stream.
    fn event(document: Option<Arc<str>>) -> Option<Result<Bytes, Infallible>> {
        document.map(|text| Ok(Bytes::from(format!("event: state\ndata: {text}\n\n"))))
    }
}

impl Stream for StateEvents {
    type Item = Result<Bytes, Infallible>;

    fn poll_next(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        if self.is_first {
            self.is_first = false;
            let current = self
                .receiver
                .as_mut()
                .and_then(|receiver| receiver.borrow_and_update().clone());
            return Poll::Ready(Self::event(current));
        }
        if self.waiting.is_none() {
            let Some(mut receiver) = self.receiver.take() else {
                return Poll::Ready(None);
            };
            self.waiting = Some(Box::pin(async move {
                let is_open = receiver.changed().await.is_ok();
                (is_open, receiver)
            }));
        }
        if let Some(waiting) = self.waiting.as_mut()
            && let Poll::Ready((is_open, mut receiver)) = waiting.as_mut().poll(context)
        {
            self.waiting = None;
            if !is_open {
                return Poll::Ready(None);
            }
            let document = receiver.borrow_and_update().clone();
            self.receiver = Some(receiver);
            let deadline = Instant::now() + CONTROL_EVENTS_KEEP_ALIVE;
            self.keep_alive.as_mut().reset(deadline);
            return Poll::Ready(Self::event(document));
        }
        if self.keep_alive.as_mut().poll(context).is_ready() {
            let deadline = Instant::now() + CONTROL_EVENTS_KEEP_ALIVE;
            self.keep_alive.as_mut().reset(deadline);
            return Poll::Ready(Some(Ok(Bytes::from_static(b": keep-alive\n\n"))));
        }
        Poll::Pending
    }
}
