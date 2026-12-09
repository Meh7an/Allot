//! The D-Bus interface of the GNOME extension. extensions.gnome.org asks extensions to reach
//! background services over D-Bus rather than HTTP, so on Linux allotd also owns
//! `tech.mehran.Allot` on the session bus. Its methods run the same handlers as the HTTP routes
//! and answer the same JSON, which `contract/` describes; a refusal is a D-Bus error named
//! after its HTTP status. Every other client keeps HTTP.
//!
//! The session bus only admits this user's processes, and allotd still asks the bus who calls
//! and refuses any other user, so no token is needed.

use std::{
    collections::HashSet,
    sync::{Arc, Mutex, PoisonError},
};

use allot_shared::{
    api::{
        AnswerOwner, AnswerRequest, ClassifyRequest, PreviewRequest, SettingsPatch, ShutdownRequest,
    },
    stop::StoppedBy,
    update::AnnounceRequest,
};
use axum::{
    Json,
    body::to_bytes,
    extract::{Path, Query, State},
    http::StatusCode,
    response::IntoResponse,
};
use tokio::{
    sync::{RwLock, RwLockReadGuard, watch},
    task::JoinHandle,
};
use zbus::{
    Connection, DBusError,
    connection::Builder,
    fdo::{RequestNameFlags, RequestNameReply},
    interface,
    message::Header,
    object_server::SignalEmitter,
};

use crate::{answers, routes, settings, state::AppState, ui, updates};

/// The well-known name allotd owns on the session bus.
pub const NAME: &str = "tech.mehran.Allot";
/// The object that carries the interface.
pub const PATH: &str = "/tech/mehran/Allot";
/// The interface; the trailing 1 is its version, raised only for a change old panels cannot
/// follow.
pub const INTERFACE: &str = "tech.mehran.Allot1";

const DBUS: &str = "org.freedesktop.DBus";
const DBUS_PATH: &str = "/org/freedesktop/DBus";
/// How many checked callers allotd remembers. A panel's connection gets a new name each time
/// it connects and the bus never reuses one, so past this many the list starts over.
const KNOWN_CALLERS: usize = 64;

/// Open while allotd takes calls: every call holds it shared while it runs, and closing takes
/// it whole, which waits for the calls in flight. `true` once closed.
type Gate = Arc<RwLock<bool>>;

/// Which bus allotd offers the interface on.
#[derive(Debug, Clone)]
pub enum PanelBus {
    /// No interface, as in the HTTP tests.
    Off,
    /// The user's session bus.
    Session,
    /// The bus at this D-Bus address, such as a test's private bus.
    Address(String),
}

/// The interface while allotd serves it.
#[derive(Debug)]
pub(crate) struct Offered {
    connection: Connection,
    announcer: JoinHandle<()>,
    gate: Gate,
}

impl Offered {
    /// Gives up the name, so a panel sees allotd stop at once rather than when the process
    /// ends, then refuses new calls and waits for those in flight: a Kill cut off halfway
    /// would leave the lease ended and its processes running.
    pub(crate) async fn close(self) {
        self.announcer.abort();
        if let Err(error) = self.connection.release_name(NAME).await {
            tracing::warn!("giving up {NAME} on D-Bus: {error}");
        }
        *self.gate.write().await = true;
    }
}

/// Serves the interface on `bus`. When the bus is missing (as inside Claude's sandbox) or the
/// name is taken, allotd logs why and keeps serving HTTP; only the GNOME extension then cannot
/// reach it.
pub(crate) async fn offer(state: AppState, bus: PanelBus) -> Option<Offered> {
    let builder = match &bus {
        PanelBus::Off => return None,
        PanelBus::Session => Builder::session(),
        PanelBus::Address(address) => Builder::address(address.as_str()),
    };
    match connect(state, builder).await {
        Ok(offered) => {
            tracing::info!("serving {INTERFACE} on D-Bus as {NAME}");
            Some(offered)
        }
        Err(error) => {
            tracing::warn!("not on D-Bus, so the GNOME extension cannot reach allotd: {error}");
            None
        }
    }
}

async fn connect(state: AppState, builder: Builder<'_>) -> zbus::Result<Offered> {
    let connection = builder.build().await?;
    let own_name = connection
        .unique_name()
        .ok_or_else(|| zbus::Error::Failure("the bus gave allotd no name".to_owned()))?;
    let own_uid = unix_user(&connection, own_name.as_str()).await?;
    let changes = state.changes.subscribe();
    let gate = Gate::default();
    let panel = Panel {
        state,
        own_uid,
        callers: Mutex::new(HashSet::new()),
        gate: gate.clone(),
    };
    connection.object_server().at(PATH, panel).await?;
    // Another allotd keeps its name; replacing it would leave its panels talking to the wrong
    // daemon.
    match connection
        .request_name_with_flags(NAME, RequestNameFlags::DO_NOT_QUEUE)
        .await?
    {
        RequestNameReply::PrimaryOwner | RequestNameReply::AlreadyOwner => {}
        RequestNameReply::InQueue | RequestNameReply::Exists => return Err(zbus::Error::NameTaken),
    }
    let announcer = tokio::spawn(announce_jobs(connection.clone(), changes));
    Ok(Offered {
        connection,
        announcer,
        gate,
    })
}

/// Emits `JobsChanged` after each change of the leases, so a panel polls at once instead of at
/// its next tick. Changes that come faster than the signals go out are sent as one.
async fn announce_jobs(connection: Connection, mut changes: watch::Receiver<u64>) {
    let emitter = match SignalEmitter::new(&connection, PATH) {
        Ok(emitter) => emitter,
        Err(error) => {
            tracing::warn!("cannot emit JobsChanged: {error}");
            return;
        }
    };
    while changes.changed().await.is_ok() {
        if let Err(error) = Panel::jobs_changed(&emitter).await {
            tracing::warn!("JobsChanged not sent: {error}");
        }
    }
}

/// The user id the bus knows for the connection `name`.
async fn unix_user(connection: &Connection, name: &str) -> zbus::Result<u32> {
    let reply = connection
        .call_method(
            Some(DBUS),
            DBUS_PATH,
            Some(DBUS),
            "GetConnectionUnixUser",
            &(name,),
        )
        .await?;
    reply.body().deserialize()
}

/// Why a call was refused. The name says what went wrong; the message is allotd's text, or for
/// the settings methods a `SettingsRefusal` as JSON.
#[derive(Debug, DBusError)]
#[zbus(prefix = "tech.mehran.Allot1.Error")]
pub enum BusError {
    /// The bus itself failed.
    #[zbus(error)]
    ZBus(zbus::Error),
    /// The caller runs as another user.
    AccessDenied(String),
    /// No such lease.
    NotFound(String),
    /// The lease belongs to another session.
    Forbidden(String),
    /// The lease's state does not allow it, or `config.toml` changed since its revision.
    Conflict(String),
    /// A value allotd rejects, or an argument that is not the JSON the method takes.
    Invalid(String),
    /// Another program holds `config.toml`.
    Held(String),
    /// No machine sample or no config file yet.
    Unavailable(String),
    /// Anything else; the details are in allotd's log.
    Failed(String),
}

impl BusError {
    fn from_status(status: StatusCode, message: String) -> Self {
        match status {
            StatusCode::NOT_FOUND => Self::NotFound(message),
            StatusCode::FORBIDDEN => Self::Forbidden(message),
            StatusCode::CONFLICT => Self::Conflict(message),
            StatusCode::BAD_REQUEST | StatusCode::UNPROCESSABLE_ENTITY => Self::Invalid(message),
            StatusCode::LOCKED => Self::Held(message),
            StatusCode::SERVICE_UNAVAILABLE => Self::Unavailable(message),
            _ => Self::Failed(message),
        }
    }
}

/// A handler's answer as the method's reply: its JSON body, or the error its status names.
async fn answer(response: impl IntoResponse) -> Result<String, BusError> {
    let response = response.into_response();
    let status = response.status();
    let body = to_bytes(response.into_body(), usize::MAX)
        .await
        .map_err(|error| BusError::Failed(format!("reading the answer: {error}")))?;
    let text = String::from_utf8_lossy(&body).into_owned();
    if status.is_success() {
        Ok(text)
    } else {
        Err(BusError::from_status(status, text))
    }
}

struct Panel {
    state: AppState,
    own_uid: u32,
    /// Connections already found to run as this user. The bus never gives a name to a second
    /// connection, so a name once checked stays checked.
    callers: Mutex<HashSet<String>>,
    gate: Gate,
}

#[interface(name = "tech.mehran.Allot1")]
impl Panel {
    /// The popup's state, `UiState` as JSON; `Unavailable` before the first sample.
    async fn get_state(
        &self,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
    ) -> Result<String, BusError> {
        let _call = self.admit(&header, connection).await?;
        let service = routes::health_of(&self.state);
        answer(ui::ui_state(&self.state, service).await.map(Json)).await
    }

    /// Ends an active lease and its commands; `KillResponse` as JSON.
    async fn kill(
        &self,
        lease: i64,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
    ) -> Result<String, BusError> {
        let _call = self.admit(&header, connection).await?;
        answer(routes::kill(State(self.state.clone()), Path(lease)).await).await
    }

    /// Takes a queued lease out of the queue; `RemoveResponse` as JSON.
    async fn remove(
        &self,
        lease: i64,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
    ) -> Result<String, BusError> {
        let _call = self.admit(&header, connection).await?;
        answer(routes::remove(State(self.state.clone()), Path(lease)).await).await
    }

    /// Answers a resize of an active lease as the user, so its session is told; the request is
    /// an `AnswerRequest` as JSON. `AnswerResponse` as JSON.
    async fn answer(
        &self,
        lease: i64,
        request: &str,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
    ) -> Result<String, BusError> {
        let _call = self.admit(&header, connection).await?;
        let request = Json::<AnswerRequest>::from_bytes(request.as_bytes())
            .map_err(|rejection| BusError::Invalid(rejection.body_text()))?;
        let owner = Query(AnswerOwner { session: None });
        answer(answers::answer(State(self.state.clone()), Path(lease), owner, request).await).await
    }

    /// Stops allotd. With `record`, the stop record says the panel stopped it, so no session
    /// starts it again; a restart passes false.
    async fn shutdown(
        &self,
        record: bool,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
    ) -> Result<(), BusError> {
        let _call = self.admit(&header, connection).await?;
        let request = record.then_some(ShutdownRequest {
            by: StoppedBy::Panel,
        });
        let stopped = routes::stop(&self.state, request, "D-Bus").await;
        answer(stopped.map(|()| StatusCode::ACCEPTED)).await?;
        Ok(())
    }

    /// Every setting with its spec and value; `SettingsState` as JSON.
    async fn get_settings(
        &self,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
    ) -> Result<String, BusError> {
        let _call = self.admit(&header, connection).await?;
        answer(settings::read(State(self.state.clone())).await).await
    }

    /// Writes a `SettingsPatch` (JSON) together or not at all; the new `SettingsState`.
    async fn change_settings(
        &self,
        patch: &str,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
    ) -> Result<String, BusError> {
        let _call = self.admit(&header, connection).await?;
        // A malformed argument is refused with a SettingsRefusal, as over HTTP.
        let patch = Json::<SettingsPatch>::from_bytes(patch.as_bytes());
        answer(settings::change(State(self.state.clone()), patch).await).await
    }

    /// What fits with a `PreviewRequest`'s unsaved changes (JSON); `FitPreview` as JSON.
    async fn preview_settings(
        &self,
        request: &str,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
    ) -> Result<String, BusError> {
        let _call = self.admit(&header, connection).await?;
        let request = Json::<PreviewRequest>::from_bytes(request.as_bytes());
        answer(settings::preview(State(self.state.clone()), request).await).await
    }

    /// How the hook treats a `ClassifyRequest`'s command line (JSON); `CommandTest` as JSON.
    async fn classify(
        &self,
        request: &str,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
    ) -> Result<String, BusError> {
        let _call = self.admit(&header, connection).await?;
        let request = Json::<ClassifyRequest>::from_bytes(request.as_bytes());
        answer(settings::classify(State(self.state.clone()), request).await).await
    }

    /// Starts a check for a newer release now and answers at once; `UpdateStatus` as JSON,
    /// which says `checking` until `GetState` shows the result. `Conflict` while the setting
    /// is off.
    async fn check_update(
        &self,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
    ) -> Result<String, BusError> {
        let _call = self.admit(&header, connection).await?;
        answer(updates::check_now(State(self.state.clone())).await).await
    }

    /// Starts `allot update` for the release the last check found, detached from allotd;
    /// `UpdateStatus` as JSON, which says `installing`. `Conflict` while the setting is off,
    /// an update runs, or no newer release is known.
    async fn start_update(
        &self,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
    ) -> Result<String, BusError> {
        let _call = self.admit(&header, connection).await?;
        answer(updates::start_update(State(self.state.clone())).await).await
    }

    /// Tells allotd a notification was raised for a release; takes an `AnnounceRequest` (JSON)
    /// and answers `UpdateStatus` as JSON, whose `announce` no longer names it.
    async fn update_announced(
        &self,
        request: &str,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &Connection,
    ) -> Result<String, BusError> {
        let _call = self.admit(&header, connection).await?;
        let request = Json::<AnnounceRequest>::from_bytes(request.as_bytes());
        answer(updates::announced(State(self.state.clone()), request).await).await
    }

    /// allotd's version, which anyone on the bus may read.
    #[zbus(property(emits_changed_signal = "const"))]
    fn version(&self) -> String {
        env!("CARGO_PKG_VERSION").to_owned()
    }

    /// A lease was queued, started, ended or killed.
    #[zbus(signal)]
    async fn jobs_changed(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
}

impl Panel {
    /// Lets a call run while allotd takes calls and the caller is this user; the call holds
    /// the returned guard until it answers, so closing waits for it.
    async fn admit(
        &self,
        header: &Header<'_>,
        connection: &Connection,
    ) -> Result<RwLockReadGuard<'_, bool>, BusError> {
        let open = self.gate.read().await;
        if *open {
            return Err(BusError::Unavailable("allotd is stopping".to_owned()));
        }
        self.check_caller(header, connection).await?;
        Ok(open)
    }

    async fn check_caller(
        &self,
        header: &Header<'_>,
        connection: &Connection,
    ) -> Result<(), BusError> {
        let sender = header
            .sender()
            .ok_or_else(|| BusError::AccessDenied("the call names no sender".to_owned()))?
            .to_string();
        if self.known_caller(&sender) {
            return Ok(());
        }
        let uid = unix_user(connection, &sender).await?;
        if uid != self.own_uid {
            return Err(BusError::AccessDenied(format!(
                "allotd serves only user {}, and the caller is user {uid}",
                self.own_uid
            )));
        }
        let mut callers = self.callers.lock().unwrap_or_else(PoisonError::into_inner);
        if callers.len() >= KNOWN_CALLERS {
            callers.clear();
        }
        callers.insert(sender);
        Ok(())
    }

    fn known_caller(&self, sender: &str) -> bool {
        self.callers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(sender)
    }
}
