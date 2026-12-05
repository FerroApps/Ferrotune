//! Playback engine channel: a command handle plus an event stream; the app
//! wraps the stream in an iced `Subscription`. Audio itself comes from
//! Spotify Soloist (`net::soloist`). The real engine here is only the
//! Connect controller loop (it observes the user's devices and watches the
//! session's health); `--mock` mode and tests use a simulated local engine.

use crate::i18n::tr;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use futures::Stream;
use tokio::sync::mpsc;

pub use super::session::SpotifySession;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EngineKind {
    Mock,
    /// The Connect controller loop; Soloist plays the audio.
    Controller,
}

#[derive(Debug)]
pub enum PlaybackCommand {
    Attach(SpotifySession),
    Load {
        uri: String,
        duration_ms: u32,
        start: bool,
        position_ms: u32,
    },
    Play,
    Pause,
    Stop,
    Seek(u32),
    /// 0.0..=1.0
    SetVolume(f32),
    /// Re-read the user's Connect devices (the picker opened).
    RefreshDevices,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RemoteCommand {
    Play,
    Pause,
    Next,
    Previous,
    Seek(u32),
    /// 0.0..=1.0
    Volume(f32),
}

/// Metadata of the track the Connect device is playing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteTrack {
    pub uri: String,
    pub name: String,
    pub artists: Vec<String>,
    pub album: String,
    pub cover_url: Option<String>,
    pub duration_ms: u32,
}

#[derive(Clone)]
pub struct PlaybackHandle(mpsc::UnboundedSender<PlaybackCommand>);

impl fmt::Debug for PlaybackHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PlaybackHandle")
    }
}

impl PlaybackHandle {
    pub fn send(&self, cmd: PlaybackCommand) {
        if self.0.send(cmd).is_err() {
            tracing::warn!("playback engine is gone");
        }
    }

    /// Detached handle for tests.
    pub fn channel() -> (Self, mpsc::UnboundedReceiver<PlaybackCommand>) {
        let (tx, rx) = mpsc::unbounded_channel();
        (Self(tx), rx)
    }
}

/// Why a track could not be played (an `Unavailable` playback event).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UnavailableReason {
    /// The access point refused the audio key with a permanent code
    /// (`error audio key 0 1`). Spotify is phasing these requests out for
    /// some accounts (librespot issue #1649); no client-side fix exists.
    AudioKeyDenied { code: u16 },
    /// The access point refused the key with a temporary code (`0 2`).
    AudioKeyTransient { code: u16 },
    /// Region / catalogue restriction or embargo ("Track is unavailable").
    Restricted,
    /// No file in a format librespot can decode.
    NoSupportedFormat,
    /// Metadata, storage-resolve or CDN request failed.
    Fetch,
    /// The file downloaded but could not be decoded.
    Decode,
    /// Nothing in the log explains it.
    Unknown,
}

impl UnavailableReason {
    pub fn is_key_denied(self) -> bool {
        matches!(self, Self::AudioKeyDenied { .. })
    }

    /// Short, user-facing explanation.
    pub fn describe(self) -> &'static str {
        match self {
            Self::AudioKeyDenied { .. } => tr(
                "Spotify is not allowing playback on this device for your account (audio key denied).",
            ),
            Self::AudioKeyTransient { .. } => tr("Spotify did not hand out the audio key in time."),
            Self::Restricted => tr("This song is not available in your country."),
            Self::NoSupportedFormat => tr("This song is not available in a supported format."),
            Self::Fetch => tr("The song could not be downloaded."),
            Self::Decode => tr("The song could not be decoded."),
            Self::Unknown => tr("This song is not available."),
        }
    }
}

#[derive(Debug, Clone)]
pub enum PlaybackEvent {
    Ready(PlaybackHandle),
    Loading {
        uri: String,
    },
    Playing {
        uri: String,
        position_ms: u32,
    },
    Paused {
        uri: String,
        position_ms: u32,
    },
    Position {
        uri: String,
        position_ms: u32,
    },
    Stopped,
    EndOfTrack {
        uri: String,
    },
    Unavailable {
        uri: String,
        reason: UnavailableReason,
    },
    /// The audio session or player died (network drop, suspend/resume,
    /// revoked token). The app must reconnect and re-attach.
    SessionLost,
    /// The user's Connect devices and what the active one plays.
    Cluster(super::connect_ctl::ClusterState),
    Error(String),
}

/// Lazily spawns the engine when first polled and yields its events.
pub fn events(kind: EngineKind) -> impl Stream<Item = PlaybackEvent> + Send + 'static {
    use futures::StreamExt;
    futures::stream::once(async move {
        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        let (ev_tx, ev_rx) = mpsc::unbounded_channel();
        match kind {
            EngineKind::Mock => {
                tokio::spawn(run_mock(cmd_rx, ev_tx));
            }
            EngineKind::Controller => {
                tokio::spawn(run_controller(cmd_rx, ev_tx));
            }
        }
        let ready =
            futures::stream::once(async move { PlaybackEvent::Ready(PlaybackHandle(cmd_tx)) });
        let rest =
            futures::stream::unfold(
                ev_rx,
                |mut rx| async move { rx.recv().await.map(|e| (e, rx)) },
            );
        ready.chain(rest)
    })
    .flatten()
}

/// Simulated engine: advances a clock while "playing".
#[derive(Debug, Default)]
pub struct MockEngine {
    pub uri: Option<String>,
    pub duration_ms: u32,
    pub position_ms: u32,
    pub playing: bool,
    pub volume: f32,
}

impl MockEngine {
    /// Apply a command, returning events to emit.
    pub fn command(&mut self, cmd: PlaybackCommand) -> Vec<PlaybackEvent> {
        match cmd {
            PlaybackCommand::Attach(_) | PlaybackCommand::RefreshDevices => vec![],
            PlaybackCommand::Load {
                uri,
                duration_ms,
                start,
                position_ms,
            } => {
                self.uri = Some(uri.clone());
                self.duration_ms = duration_ms;
                self.position_ms = position_ms;
                self.playing = start;
                let mut v = vec![PlaybackEvent::Loading { uri: uri.clone() }];
                v.push(if start {
                    PlaybackEvent::Playing { uri, position_ms }
                } else {
                    PlaybackEvent::Paused { uri, position_ms }
                });
                v
            }
            PlaybackCommand::Play => self.set_playing(true),
            PlaybackCommand::Pause => self.set_playing(false),
            PlaybackCommand::Stop => {
                self.uri = None;
                self.playing = false;
                vec![PlaybackEvent::Stopped]
            }
            PlaybackCommand::Seek(ms) => {
                self.position_ms = ms.min(self.duration_ms);
                self.status_event().into_iter().collect()
            }
            PlaybackCommand::SetVolume(v) => {
                self.volume = v.clamp(0.0, 1.0);
                vec![]
            }
        }
    }

    fn set_playing(&mut self, playing: bool) -> Vec<PlaybackEvent> {
        if self.uri.is_none() {
            return vec![];
        }
        self.playing = playing;
        self.status_event().into_iter().collect()
    }

    fn status_event(&self) -> Option<PlaybackEvent> {
        let uri = self.uri.clone()?;
        Some(if self.playing {
            PlaybackEvent::Playing {
                uri,
                position_ms: self.position_ms,
            }
        } else {
            PlaybackEvent::Paused {
                uri,
                position_ms: self.position_ms,
            }
        })
    }

    /// Advance the clock by `dt_ms`.
    pub fn tick(&mut self, dt_ms: u32) -> Vec<PlaybackEvent> {
        let Some(uri) = self.uri.clone().filter(|_| self.playing) else {
            return vec![];
        };
        self.position_ms = self.position_ms.saturating_add(dt_ms);
        if self.position_ms >= self.duration_ms {
            self.playing = false;
            self.position_ms = self.duration_ms;
            vec![PlaybackEvent::EndOfTrack { uri }]
        } else {
            vec![PlaybackEvent::Position {
                uri,
                position_ms: self.position_ms,
            }]
        }
    }
}

async fn run_mock(
    mut cmd_rx: mpsc::UnboundedReceiver<PlaybackCommand>,
    ev_tx: mpsc::UnboundedSender<PlaybackEvent>,
) {
    let mut engine = MockEngine::default();
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    loop {
        let events = tokio::select! {
            cmd = cmd_rx.recv() => match cmd {
                Some(c) => engine.command(c),
                None => return,
            },
            _ = tick.tick() => engine.tick(1000),
        };
        for e in events {
            if ev_tx.send(e).is_err() {
                return;
            }
        }
    }
}

async fn run_controller(
    mut cmd_rx: mpsc::UnboundedReceiver<PlaybackCommand>,
    ev_tx: mpsc::UnboundedSender<PlaybackEvent>,
) {
    let mut session: Option<librespot_core::Session> = None;
    // Connect controller: the user's devices (net::connect_ctl).
    let refresh = Arc::new(tokio::sync::Notify::new());
    let mut observer: Option<tokio::task::JoinHandle<()>> = None;
    let (cluster_tx, mut cluster_rx) = mpsc::unbounded_channel();
    let mut health = tokio::time::interval(Duration::from_secs(2));
    health.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    loop {
        tokio::select! {
            cmd = cmd_rx.recv() => match cmd {
                Some(PlaybackCommand::Attach(new_session)) => {
                    if let Some(o) = observer.take() {
                        o.abort();
                    }
                    if new_session.dealer {
                        let s = new_session.session.clone();
                        let own = s.device_id().to_owned();
                        observer = Some(tokio::spawn(super::connect_ctl::observe(
                            s,
                            own,
                            crate::config::APP_NAME.to_owned(),
                            refresh.clone(),
                            cluster_tx.clone(),
                        )));
                    }
                    session = Some(new_session.session.clone());
                }
                Some(PlaybackCommand::RefreshDevices) => refresh.notify_one(),
                // Soloist plays; transport commands are not for this engine.
                Some(_) => {}
                None => {
                    if let Some(o) = observer.take() {
                        o.abort();
                    }
                    return;
                }
            },
            _ = health.tick() => {
                // Report a dead session once and forget it until a new one
                // is attached.
                if session.as_ref().is_some_and(librespot_core::Session::is_invalid) {
                    session = None;
                    tracing::warn!("audio session lost");
                    let _ = ev_tx.send(PlaybackEvent::SessionLost);
                }
            }
            Some(c) = cluster_rx.recv() => {
                if ev_tx.send(PlaybackEvent::Cluster(c)).is_err() {
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(start: bool) -> PlaybackCommand {
        PlaybackCommand::Load {
            uri: "spotify:track:a".into(),
            duration_ms: 2500,
            start,
            position_ms: 0,
        }
    }

    #[test]
    fn mock_engine_plays_to_end() {
        let mut e = MockEngine::default();
        let ev = e.command(load(true));
        assert!(matches!(ev.last(), Some(PlaybackEvent::Playing { .. })));
        assert!(matches!(
            e.tick(1000)[0],
            PlaybackEvent::Position {
                position_ms: 1000,
                ..
            }
        ));
        e.command(PlaybackCommand::Pause);
        assert!(e.tick(1000).is_empty(), "paused clock must not advance");
        e.command(PlaybackCommand::Play);
        e.tick(1000);
        assert!(matches!(e.tick(1000)[0], PlaybackEvent::EndOfTrack { .. }));
    }

    #[test]
    fn mock_engine_seek_and_stop() {
        let mut e = MockEngine::default();
        assert!(
            e.command(PlaybackCommand::Play).is_empty(),
            "nothing loaded"
        );
        e.command(load(false));
        let ev = e.command(PlaybackCommand::Seek(99_999));
        assert!(matches!(
            ev[0],
            PlaybackEvent::Paused {
                position_ms: 2500,
                ..
            }
        ));
        assert!(matches!(
            e.command(PlaybackCommand::Stop)[0],
            PlaybackEvent::Stopped
        ));
    }
}
