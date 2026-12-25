//! Watches the content folder on a thread of its own, to take in what another program
//! writes there. It looks at the files instead of asking the system to tell, which
//! works the same everywhere and costs little for a folder of this size.

use crate::content;
use std::{
    path::PathBuf,
    sync::mpsc::{channel, Receiver},
    thread,
    time::Duration,
};

/// The time between two looks.
const PAUSE: Duration = Duration::from_millis(300);

pub struct Watch {
    changes: Receiver<()>,
}

impl Watch {
    pub fn new(root: Option<PathBuf>) -> Self {
        let (tell, changes) = channel();
        if let Some(root) = root {
            let mut told = content::snapshot(&root);
            thread::spawn(move || {
                let mut last = told.clone();
                loop {
                    thread::sleep(PAUSE);
                    let now = content::snapshot(&root);
                    // Said once it holds still, so that a file is not read while it
                    // is being written.
                    if now == last && now != told {
                        told.clone_from(&now);
                        if tell.send(()).is_err() {
                            return;
                        }
                    }
                    last = now;
                }
            });
        }
        Self { changes }
    }

    /// Whether the folder changed since this was last asked.
    pub fn changed(&self) -> bool {
        self.changes.try_iter().count() > 0
    }
}
