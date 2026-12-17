//! One authenticated event stream per workspace. Each topic has one producer,
//! regardless of the number of tabs. A slow reader only retains the latest value.
use crate::{AppState, auth, data::*, error::Result, instances, jobs, models};
use axum::{
    extract::{Query, State},
    http::HeaderMap,
    response::{IntoResponse, Response, Sse, sse::Event},
};
use futures_util::{Stream, StreamExt, stream};
use serde::Deserialize;
use serde_json::json;
use std::{
    collections::HashMap,
    convert::Infallible,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::{Notify, watch};
use tokio_util::sync::CancellationToken;

#[derive(Hash, PartialEq, Eq, Clone)]
enum Topic {
    Instances,
    Activity,
    Status(String, bool),
    Setup(String),
    Transfer(String, String),
}

#[derive(Default, Clone)]
struct Feed {
    latest: watch::Sender<Option<Event>>,
    wake: Arc<Notify>,
}

#[derive(Default)]
pub(crate) struct Hub {
    feeds: Mutex<HashMap<Topic, Feed>>,
    sessions: watch::Sender<()>,
    pub stop: CancellationToken,
}

impl Hub {
    fn wake(&self, topic: &Topic) {
        if let Some(feed) = self.feeds.lock().unwrap().get(topic) {
            feed.wake.notify_one();
        }
    }

    pub fn activity_changed(&self) {
        self.wake(&Topic::Activity);
    }

    pub fn sessions_changed(&self) {
        self.sessions.send_replace(());
    }

    pub fn instances_changed(&self) {
        self.wake(&Topic::Instances);
    }

    pub fn status_changed(&self, id: &str) {
        for active in [false, true] {
            self.wake(&Topic::Status(id.into(), active));
        }
    }

    pub fn setup_changed(&self, id: &str) {
        self.wake(&Topic::Setup(id.into()));
    }

    pub fn transfer_changed(&self, instance: &str, task: &str) {
        self.wake(&Topic::Transfer(instance.into(), task.into()));
    }

    fn listen(&self, s: &AppState, topic: Topic) -> impl Stream<Item = Event> + use<> {
        let mut feeds = self.feeds.lock().unwrap();
        let mut receiver = if let Some(feed) = feeds.get(&topic) {
            feed.latest.subscribe()
        } else {
            let feed = Feed::default();
            let receiver = feed.latest.subscribe();
            feeds.insert(topic.clone(), feed.clone());
            tokio::spawn(produce(s.clone(), topic, feed));
            receiver
        };
        // Reconnects always receive a complete snapshot, even without a new change.
        if receiver.borrow().is_some() {
            receiver.mark_changed();
        }
        stream::unfold(receiver, |mut receiver| async move {
            receiver.changed().await.ok()?;
            let event = receiver.borrow_and_update().clone()?;
            Some((event, receiver))
        })
    }
}

fn event(name: &str, value: &Value) -> Event {
    Event::default().event(name).data(value.to_string())
}

impl Topic {
    async fn read(&self, s: &AppState) -> Result<(&'static str, Value, Duration)> {
        let idle = Duration::from_secs(30);
        match self {
            Self::Instances => Ok(("instances", instances::list_snapshot(s)?, idle)),
            Self::Activity => Ok(("activity", jobs::activity(s)?, idle)),
            Self::Status(id, active) => {
                let snapshot = instances::status_snapshot(s, std::slice::from_ref(id)).await;
                let engine = &snapshot["statuses"][id];
                let delay = if engine["status"] == "starting" {
                    Duration::from_millis(2500)
                } else {
                    Duration::from_secs(if *active { 6 } else { 60 })
                };
                Ok(("status", snapshot, delay))
            }
            Self::Setup(id) => {
                let progress = instances::setup_snapshot(s, id).await?;
                let delay = match json_str(&progress["state"]) {
                    "install" | "check" => Duration::from_millis(1100),
                    _ => idle,
                };
                Ok((
                    "setup",
                    json!({"instance_id":id,"progress":progress}),
                    delay,
                ))
            }
            Self::Transfer(instance, id) => {
                let mut data = json!({"instance_id":instance,"id":id});
                let delay = match models::transfer_snapshot(s, instance, id).await {
                    Ok(task) => {
                        let active = models::transfer_active(&task);
                        data["task"] = task;
                        if active {
                            Duration::from_millis(1800)
                        } else {
                            Duration::MAX
                        }
                    }
                    Err(err) => {
                        data["status"] = json!(err.0.as_u16());
                        data["error"] = err.1;
                        if err.0.as_u16() == 404 {
                            Duration::MAX
                        } else {
                            Duration::from_secs(5)
                        }
                    }
                };
                Ok(("transfer", data, delay))
            }
        }
    }
}

async fn produce(s: AppState, topic: Topic, feed: Feed) {
    let mut previous = Value::Null;
    loop {
        let update = async {
            let (name, value, delay) = topic
                .read(&s)
                .await
                .unwrap_or_else(|_| ("unavailable", json!({}), Duration::from_secs(5)));
            if previous != value {
                feed.latest.send_replace(Some(event(name, &value)));
                previous = value;
            }
            tokio::select! {
                _ = feed.wake.notified() => {
                    // Two consecutive checks can finish with exactly the same result.
                    if matches!(topic, Topic::Setup(_)) { previous = Value::Null; }
                },
                _ = tokio::time::sleep(delay), if delay != Duration::MAX => {},
            }
        };
        tokio::select! {
            _ = s.events.stop.cancelled() => break,
            _ = feed.latest.closed() => {
                // A new listener may have subscribed between closed() and this lock.
                let mut feeds = s.events.feeds.lock().unwrap();
                if feed.latest.receiver_count() == 0 {
                    feeds.remove(&topic);
                    return;
                }
            },
            _ = update => {}
        }
    }
    s.events.feeds.lock().unwrap().remove(&topic);
}

#[derive(Deserialize, Default)]
pub(crate) struct Subscription {
    #[serde(default)]
    all: bool,
    setup: Option<String>,
    transfer_instance: Option<String>,
    transfer: Option<String>,
}

pub(crate) async fn subscribe(
    State(s): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<Subscription>,
) -> Result<Response> {
    let list = instances::list_snapshot(&s)?;
    let mut topics = vec![Topic::Instances, Topic::Activity];
    for instance in array(&list["instances"]) {
        let id = json_str(&instance["id"]);
        let active = list["active_id"] == id;
        if active || query.all {
            topics.push(Topic::Status(id.to_owned(), active));
        }
        if query.setup.as_deref() == Some(id) {
            topics.push(Topic::Setup(id.to_owned()));
        }
        if query.transfer_instance.as_deref() == Some(id)
            && let Some(task) = &query.transfer
        {
            topics.push(Topic::Transfer(id.to_owned(), task.clone()));
        }
    }
    let updates = stream::select_all(
        topics
            .into_iter()
            .map(|topic| Box::pin(s.events.listen(&s, topic))),
    );
    let token = auth::cookie(&headers);
    let sessions = s.events.sessions.subscribe();
    let mut heartbeat = tokio::time::interval(Duration::from_secs(15));
    heartbeat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let stream = stream::unfold(
        (s, updates, sessions, heartbeat),
        move |(s, mut updates, mut sessions, mut heartbeat)| {
            let token = token.clone();
            async move {
                let next = tokio::select! {
                    biased;
                    _ = s.events.stop.cancelled() => return None,
                    _ = async { tokio::select! { _ = sessions.changed() => {}, _ = heartbeat.tick() => {} } } => {
                        if !auth::session_value(&s, token).is_ok_and(|session| session["authenticated"] == true) {
                            return None;
                        }
                        Event::default().event("ping").data("1")
                    },
                    message = updates.next() => message?,
                };
                Some((Ok::<_, Infallible>(next), (s, updates, sessions, heartbeat)))
            }
        },
    );
    Ok(([("x-accel-buffering", "no")], Sse::new(stream)).into_response())
}
