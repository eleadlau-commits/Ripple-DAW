//! Comping on the take lanes (N7b; app.js promoteTake, stepTake): Enter (`take-promote`) puts
//! the take range selected in the comp, ↑ ↓ (`take-up`, `take-down`) let the take above or below
//! play it. The take lanes themselves are the arrangement's (`arrange/takes.rs`); every change
//! is ripple-song's `compRange`.

use crate::app::Workspace;

/// The commands this file runs.
pub const USABLE: [&str; 3] = ["take-promote", "take-up", "take-down"];

/// The take range selected, as Paste Bounced Audio lands a new take in it (bounce.js
/// pasteTargetOf with ui.takeSel).
#[derive(Clone, Debug, PartialEq)]
pub struct SelTake {
    pub lane: usize,
    pub group: String,
    pub from: f64,
    pub origin: f64,
    pub length: f64,
    pub stretch: f64,
}

impl Workspace {
    /// Runs one of [`USABLE`]: None if it isn't this file's.
    pub(crate) fn takes_run(&mut self, id: &str) -> Option<()> {
        if !USABLE.contains(&id) {
            return None;
        }
        let a = &mut self.view.arrange;
        let (cmd, say) = match id {
            "take-promote" => match a.takes.promote() {
                Some(c) => (Some(c), "Comped".to_string()),
                None => (None, "Select a range on a take lane first".to_string()),
            },
            _ => {
                let dir = if id == "take-up" { -1 } else { 1 };
                let clips = a.sel.clips.clone();
                match a.takes.step(dir, &clips) {
                    Some((c, say)) => {
                        // The range now selected on its take lane, not the segment.
                        a.sel.clips.clear();
                        (c, say)
                    }
                    None => (
                        None,
                        "Select a range on a take lane or a comp's segment first".to_string(),
                    ),
                }
            }
        };
        if let Some(c) = cmd {
            if let Err(e) = self.apply(c) {
                self.status = e.to_string();
                return Some(());
            }
        }
        self.status = say;
        Some(())
    }

    /// The take range selected on a take lane, for Paste Bounced Audio.
    pub(crate) fn comp_selected_take(&self) -> Option<SelTake> {
        let tk = &self.view.arrange.takes;
        let s = tk.sel.as_ref()?;
        let g = tk.group(&s.group)?;
        Some(SelTake {
            lane: g.lane,
            group: g.id.clone(),
            from: s.from,
            origin: g.origin,
            length: g.length,
            stretch: g.stretch,
        })
    }

    /// Whether the take lanes have the keys (a take range or a comp segment selected).
    pub(crate) fn takes_have_keys(&self) -> bool {
        let a = &self.view.arrange;
        a.takes.has_keys(&a.sel.clips)
    }
}
