//! A native close request (including Alt+F4 on Windows) can arrive in any battle dialog.
use crate::{display_preferences, title_screen::{self, locale}};
use macroquad::prelude::{is_quit_requested, next_frame, prevent_quit};
use std::{cell::RefCell, error::Error, future::{Future, poll_fn}, path::{Path, PathBuf}, pin::pin, task::Poll};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Destination { Title, Desktop }

thread_local! { static BATTLE: RefCell<Option<PathBuf>> = const { RefCell::new(None) }; }

pub(super) struct InBattle;
impl InBattle {
    pub fn enter(root: &Path) -> Self {
        BATTLE.replace(Some(root.to_owned()));
        Self
    }
}
impl Drop for InBattle {
    fn drop(&mut self) { BATTLE.replace(None); }
}

pub(super) async fn watch_window(app: impl Future<Output = Result<(), Box<dyn Error>>>) -> Result<(), Box<dyn Error>> {
    prevent_quit();
    let mut app = pin!(app);
    loop {
        // Keep the current screen future suspended and intact during the confirmation.
        let outcome = poll_fn(|cx| match app.as_mut().poll(cx) {
            Poll::Pending if is_quit_requested() => Poll::Ready(None),
            other => other.map(Some),
        }).await;
        if let Some(result) = outcome { return result; }
        let Some(root) = BATTLE.with_borrow(Clone::clone) else { return Ok(()) };
        let language = locale::saved(&display_preferences::config_directory()?)?;
        if title_screen::confirm_quit(&root, &locale::Locale::load(&root, language)?).await? {
            return Ok(());
        }
        next_frame().await;
    }
}
