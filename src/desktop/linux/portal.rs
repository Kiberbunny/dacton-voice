//! Wayland shortcut permission and activation stay with the desktop.
//! Never prompt on initial startup. A permissions dialog is opened by an
//! explicit click, or a previous binding is resumed through the same portal.
use super::{Action, App, Desktop};
use ashpd::desktop::global_shortcuts::{GlobalShortcuts, NewShortcut, Shortcut};
use futures_util::StreamExt;
use std::{
    os::unix::net::UnixDatagram,
    sync::{Arc, mpsc},
};
use tokio::sync::mpsc as async_channel;

const ID: &str = "dacton-voice-gigaam-toggle";
enum Event {
    Available(String),
    Toggle,
    Unavailable,
    ConfigureFailed,
}
pub struct Portal {
    events: mpsc::Receiver<Event>,
    configure: async_channel::Sender<()>,
}
fn label(list: &[Shortcut]) -> String {
    list.iter()
        .find(|k| k.id() == ID)
        .map(|k| k.trigger_description().to_string())
        .unwrap_or_default()
}

impl Portal {
    pub fn spawn(wake: Arc<UnixDatagram>) -> Self {
        let (tx, events) = mpsc::channel();
        let (configure, cmd) = async_channel::channel(1);
        std::thread::spawn(move || {
            let send = |event| {
                if tx.send(event).is_ok() {
                    let _ = wake.send(&[0]);
                }
            };
            if let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                let _ = rt.block_on(run(&send, cmd));
            }
            send(Event::Unavailable);
        });
        Self { events, configure }
    }
    pub fn poll(&self, a: &mut App, os: &mut Desktop) {
        if std::mem::take(&mut a.configure_portal) {
            let _ = self.configure.try_send(());
        }
        for e in self.events.try_iter() {
            match e {
                Event::Unavailable => a.portal_label = None,
                Event::ConfigureFailed => {
                    a.status = "Измените сочетание в настройках рабочего стола".into()
                }
                Event::Available(s) => a.portal_label = Some(s),
                Event::Toggle => a.act(Action::Toggle, os),
            }
            a.dirty = true;
        }
    }
}

async fn run(
    send: &impl Fn(Event),
    mut configure: async_channel::Receiver<()>,
) -> Result<(), ashpd::Error> {
    let portal = GlobalShortcuts::new().await?;
    let key = NewShortcut::new(ID, "Dacton Voice (GigaAM v4) — начать или завершить диктовку");
    let mut requested = false;
    loop {
        let session = portal.create_session(Default::default()).await?;
        // ashpd serializes a session as its D-Bus object path.
        let path = serde_json::to_value(&session)
            .ok()
            .and_then(|v| v.as_str().map(String::from));
        let mut activations = portal.receive_activated().await?;
        let mut changes = portal.receive_shortcuts_changed().await?;
        let closed = session.receive_closed().await?;
        tokio::pin!(closed);
        let old = portal
            .list_shortcuts(&session, Default::default())
            .await?
            .response()?;
        if !requested && !old.shortcuts().iter().any(|entry| entry.id() == ID) {
            send(Event::Available(String::new()));
            if configure.recv().await.is_none() {
                return Ok(());
            }
        }
        let result = portal
            .bind_shortcuts(
                &session,
                std::slice::from_ref(&key),
                None,
                Default::default(),
            )
            .await?;
        match result.response() {
            Ok(reply) => {
                send(Event::Available(label(reply.shortcuts())));
            }
            Err(_) => {
                let _ = session.close().await;
                send(Event::Available(String::new()));
                if configure.recv().await.is_none() {
                    return Ok(());
                }
                requested = true;
                continue;
            }
        }
        loop {
            tokio::select! {
                Some(event)=activations.next()=>{
                    if event.shortcut_id()==ID && path.as_deref()==Some(event.session_handle().as_str()){
                        send(Event::Toggle);
                    }
                }
                Some(event)=changes.next()=>{
                    if path.as_deref()==Some(event.session_handle().as_str()){
                        send(Event::Available(label(event.shortcuts())));
                    }
                }
                _=closed.next()=>return Ok(()),
                request=configure.recv()=>{
                    if request.is_none(){return Ok(());}
                    if portal.version()<2 || portal.configure_shortcuts(&session,None,Default::default()).await.is_err(){
                        send(Event::ConfigureFailed);
                    }
                }
            }
        }
    }
}
