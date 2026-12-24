//! Linux, straight to the desktop's notification server over D-Bus: unlike
//! notify-rust, one connection and one listening thread serve every
//! notification, however many a phone has up.

use super::Post;
use std::collections::HashMap;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use zbus::blocking::Connection;
use zbus::zvariant::Value;

/// `NotificationClosed`'s reason for "the user dismissed it".
const DISMISSED_BY_USER: u32 = 2;

#[zbus::proxy(
    interface = "org.freedesktop.Notifications",
    default_service = "org.freedesktop.Notifications",
    default_path = "/org/freedesktop/Notifications",
    gen_blocking = true,
    gen_async = false
)]
trait Notifications {
    #[allow(clippy::too_many_arguments)]
    fn notify(
        &self,
        app_name: &str,
        replaces_id: u32,
        app_icon: &str,
        summary: &str,
        body: &str,
        actions: &[&str],
        hints: HashMap<&str, Value<'_>>,
        expire_timeout: i32,
    ) -> zbus::Result<u32>;
    fn close_notification(&self, id: u32) -> zbus::Result<()>;
    #[zbus(signal)]
    fn notification_closed(&self, id: u32, reason: u32) -> zbus::Result<()>;
}

enum Job {
    Post(Post),
    Withdraw(String),
}

struct Up {
    id: String,
    on_dismiss: Box<dyn FnOnce() + Send>,
}

/// What's up, by the server's number for it.
type AllUp = Arc<Mutex<HashMap<u32, Up>>>;

fn jobs() -> &'static Sender<Job> {
    static JOBS: OnceLock<Sender<Job>> = OnceLock::new();
    JOBS.get_or_init(|| {
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let result = Connection::session().and_then(|connection| run(&connection, rx));
            if let Err(e) = result {
                tracing::warn!("can't show other devices' notifications: {e}");
            }
        });
        tx
    })
}

pub fn post(post: Post) {
    let _ = jobs().send(Job::Post(post));
}

pub fn withdraw(id: String) {
    let _ = jobs().send(Job::Withdraw(id));
}

fn run(connection: &Connection, jobs: std::sync::mpsc::Receiver<Job>) -> zbus::Result<()> {
    let server = NotificationsProxy::new(connection)?;
    let up = AllUp::default();
    // Subscribed before anything is posted, so no close is missed.
    let closed = server.receive_notification_closed()?;
    std::thread::spawn({
        let up = up.clone();
        move || {
            for signal in closed {
                let Ok(args) = signal.args() else { continue };
                // Taken out for any reason; the lock is held while posting,
                // so one closed straight away is in here by now.
                let gone = up.lock().unwrap().remove(&args.id);
                if let (Some(gone), DISMISSED_BY_USER) = (gone, args.reason) {
                    (gone.on_dismiss)();
                }
            }
        }
    });
    for job in jobs {
        match job {
            Job::Post(post) => {
                let mut up = up.lock().unwrap();
                let replaces = up.iter().find(|(_, shown)| shown.id == post.id).map_or(0, |(number, _)| *number);
                let text = match &post.title {
                    Some(title) => format!("{title}\n{}", post.text),
                    None => post.text,
                };
                let hints = HashMap::from([
                    ("desktop-entry", Value::from("continuity")),
                    ("urgency", Value::from(if post.silent { 0u8 } else { 1u8 })),
                ]);
                // Bodies are read as markup by servers such as GNOME's.
                match server.notify("Continuity", replaces, "continuity", &post.source, &crate::escape_markup(&text), &[], hints, -1) {
                    Ok(number) => {
                        up.remove(&replaces);
                        up.insert(number, Up { id: post.id, on_dismiss: post.on_dismiss });
                    }
                    Err(e) => tracing::debug!("notification not shown: {e}"),
                }
            }
            Job::Withdraw(id) => {
                let mut up = up.lock().unwrap();
                let number = up.iter().find(|(_, shown)| shown.id == id).map(|(number, _)| *number);
                if let Some(number) = number {
                    // Out of the map first: its close isn't a dismissal.
                    up.remove(&number);
                    let _ = server.close_notification(number);
                }
            }
        }
    }
    Ok(())
}
