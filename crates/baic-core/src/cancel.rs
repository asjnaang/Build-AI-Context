//! A flag a client sets to stop a running scan or export.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// The error text of a stopped request.
pub const CANCELED: &str = "The request was canceled.";

/// Shared by the thread that reads messages and the one that works. The default is never canceled.
#[derive(Debug, Clone, Default)]
pub struct Cancel(Option<Arc<AtomicBool>>);

impl Cancel {
    pub fn new() -> Self {
        Cancel(Some(Arc::new(AtomicBool::new(false))))
    }

    pub fn cancel(&self) {
        if let Some(flag) = &self.0 {
            flag.store(true, Ordering::Relaxed);
        }
    }

    pub fn is_canceled(&self) -> bool {
        self.0
            .as_ref()
            .is_some_and(|flag| flag.load(Ordering::Relaxed))
    }

    /// `Err(CANCELED)` once canceled, for `?` between steps.
    pub fn check(&self) -> Result<(), String> {
        if self.is_canceled() {
            Err(CANCELED.to_string())
        } else {
            Ok(())
        }
    }
}
