//! macOS, through UserNotifications (see notifications_mac.rs for why).

use super::Post;
use mac_usernotifications::{Action, Notification};
use std::sync::OnceLock;
use std::time::Duration;
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};

/// How often one still up is checked for having been cleared with Clear All,
/// which macOS doesn't report (see notifications_mac.rs) — only so that its
/// task ends. That isn't passed on to the phone as a dismissal: macOS drops
/// old notifications by itself too, and the two look the same from here.
const STILL_THERE_POLL: Duration = Duration::from_secs(60);

enum Job {
    Post(Post),
    Withdraw(String),
}

/// One thread for all of them, however many are up; jobs run in order, so a
/// removal never overtakes the notification it's for.
fn jobs() -> &'static UnboundedSender<Job> {
    static JOBS: OnceLock<UnboundedSender<Job>> = OnceLock::new();
    JOBS.get_or_init(|| {
        let (tx, mut rx) = unbounded_channel();
        std::thread::spawn(move || {
            let runtime = match tokio::runtime::Builder::new_current_thread().enable_time().build() {
                Ok(runtime) => runtime,
                Err(e) => return tracing::warn!("can't show other devices' notifications: {e}"),
            };
            runtime.block_on(async move {
                while let Some(job) = rx.recv().await {
                    match job {
                        Job::Post(post) => show(post).await,
                        Job::Withdraw(id) => mac_usernotifications::close_delivered(&id).await,
                    }
                }
            });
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

async fn show(post: Post) {
    // The button is what makes macOS report a dismissal at all: without one
    // it says nothing when a notification is closed.
    let notification = Notification::new()
        .id(&post.id)
        .title(&post.source)
        .maybe_subtitle(post.title)
        .message(&post.text)
        .action(Action::button("dismiss", "Dismiss"));
    let notification = if post.silent { notification } else { notification.default_sound() };
    let handle = match notification.send().await {
        Ok(handle) => handle,
        Err(e) => return tracing::debug!("notification not shown (expected for an unbundled binary): {e}"),
    };
    let (id, on_dismiss) = (post.id, post.on_dismiss);
    tokio::spawn(async move {
        tokio::select! {
            // An error is this one having been replaced by a newer version,
            // which has a task of its own.
            response = handle.response() => {
                if response.is_ok_and(|r| r.is_dismiss_action() || r.action_identifier == "dismiss") {
                    on_dismiss();
                }
            }
            () = gone(&id) => {}
        }
    });
}

async fn gone(id: &str) {
    loop {
        tokio::time::sleep(STILL_THERE_POLL).await;
        if !mac_usernotifications::get_delivered_notification_ids().await.iter().any(|delivered| delivered == id) {
            return;
        }
    }
}
