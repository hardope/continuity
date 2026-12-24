//! Windows, with toasts made directly rather than through notify-rust, which
//! can neither replace one nor take one away again.

use super::Post;
use crate::APP_ID;
use std::collections::HashMap;
use std::sync::mpsc::{channel, Sender};
use std::sync::OnceLock;
use windows::core::HSTRING;
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::TypedEventHandler;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::UI::Notifications::{ToastDismissalReason, ToastDismissedEventArgs, ToastNotification, ToastNotificationManager};

/// Keeps these apart from Continuity's own notifications.
const GROUP: &str = "devices";

enum Job {
    Post(Post),
    Withdraw(String),
}

fn jobs() -> &'static Sender<Job> {
    static JOBS: OnceLock<Sender<Job>> = OnceLock::new();
    JOBS.get_or_init(|| {
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            // Fails only if this thread already has COM set up, which it hasn't.
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            // A toast has to stay alive for its Dismissed event to arrive.
            let mut toasts: HashMap<String, ToastNotification> = HashMap::new();
            for job in rx {
                let result = match job {
                    Job::Post(post) => {
                        let id = post.id.clone();
                        show(post).map(|toast| {
                            toasts.insert(id, toast);
                        })
                    }
                    Job::Withdraw(id) => {
                        toasts.remove(&id);
                        ToastNotificationManager::History()
                            .and_then(|history| history.RemoveGroupedTagWithId(&HSTRING::from(id), &HSTRING::from(GROUP), &HSTRING::from(APP_ID)))
                    }
                };
                if let Err(e) = result {
                    tracing::debug!("couldn't show or remove a device's notification: {e}");
                }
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

/// Escaped, and without the control characters XML can't hold at all: a
/// single one would make the whole toast fail to load.
fn xml(text: &str) -> String {
    text.chars()
        .filter(|c| matches!(c, '\n' | '\t') || !(c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}')))
        .collect::<String>()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn show(post: Post) -> windows::core::Result<ToastNotification> {
    let title = post.title.map(|title| format!("<text>{}</text>", xml(&title))).unwrap_or_default();
    let audio = if post.silent { r#"<audio silent="true"/>"# } else { "" };
    let document = XmlDocument::new()?;
    document.LoadXml(&HSTRING::from(format!(
        r#"<toast><visual><binding template="ToastGeneric">{title}<text>{}</text><text placement="attribution">{}</text></binding></visual>{audio}</toast>"#,
        xml(&post.text),
        xml(&post.source)
    )))?;
    let toast = ToastNotification::CreateToastNotification(&document)?;
    // The same tag and group replace the version already there.
    toast.SetTag(&HSTRING::from(&post.id))?;
    toast.SetGroup(&HSTRING::from(GROUP))?;
    // Straight to the notification center, without a banner.
    toast.SetSuppressPopup(post.silent)?;
    let on_dismiss = std::sync::Mutex::new(Some(post.on_dismiss));
    toast.Dismissed(&TypedEventHandler::<ToastNotification, ToastDismissedEventArgs>::new(move |_, args| {
        // Not when its banner merely timed out: it's still in the
        // notification center then.
        if let Some(args) = args {
            if args.Reason()? == ToastDismissalReason::UserCanceled {
                if let Some(on_dismiss) = on_dismiss.lock().unwrap().take() {
                    on_dismiss();
                }
            }
        }
        Ok(())
    }))?;
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP_ID))?.Show(&toast)?;
    Ok(toast)
}
