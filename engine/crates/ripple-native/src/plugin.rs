//! A plug-in's control half, run in the app itself or in a sandbox of its own (crash
//! isolation, `ripple_vst3::sandbox`): the backend talks to either the same way.

use ripple_vst3::sandbox::SandboxControl;

/// Plug-ins run in sandboxes unless the page says otherwise (its setting, kept on the computer,
/// on by default) or the plug-in is set to run in the app; ARA plug-ins always run in the app.
pub const SANDBOX_BY_DEFAULT: bool = true;
use ripple_vst3::{ClassInfo, Edit, Error, Param, Vst3};

pub enum Control {
    Local(Vst3),
    Sandboxed(SandboxControl),
}

impl Control {
    pub fn info(&self) -> &ClassInfo {
        match self {
            Control::Local(p) => &p.info,
            Control::Sandboxed(p) => &p.info,
        }
    }

    /// Whether it runs in a sandbox.
    pub fn sandboxed(&self) -> bool {
        matches!(self, Control::Sandboxed(_))
    }

    /// Whether its sandbox crashed: it is silent until loaded again.
    pub fn crashed(&self) -> bool {
        match self {
            Control::Local(_) => false,
            Control::Sandboxed(p) => p.crashed(),
        }
    }

    /// Blocks its sandbox answered too late (stood in for), and every block it played: (0, 0)
    /// in the app.
    pub fn late(&self) -> (u64, u64) {
        match self {
            Control::Local(_) => (0, 0),
            Control::Sandboxed(p) => (p.late(), p.blocks()),
        }
    }

    /// Its sidechain input and extra outputs (W1).
    pub fn buses(&self) -> ripple_vst3::Buses {
        match self {
            Control::Local(p) => p.buses(),
            Control::Sandboxed(p) => p.buses(),
        }
    }

    pub fn params(&self) -> Vec<Param> {
        match self {
            Control::Local(p) => p.params(),
            Control::Sandboxed(p) => p.params(),
        }
    }

    pub fn param_text(&self, id: u32, value: f64) -> String {
        match self {
            Control::Local(p) => p.param_text(id, value),
            Control::Sandboxed(p) => p.param_text(id, value),
        }
    }

    pub fn set_param(&self, id: u32, value: f64) {
        match self {
            Control::Local(p) => p.set_param(id, value),
            Control::Sandboxed(p) => p.set_param(id, value),
        }
    }

    pub fn show_param(&self, id: u32, value: f64) {
        match self {
            Control::Local(p) => p.show_param(id, value),
            Control::Sandboxed(p) => p.show_param(id, value),
        }
    }

    pub fn take_edits(&self) -> Vec<Edit> {
        match self {
            Control::Local(p) => p.take_edits(),
            Control::Sandboxed(p) => p.take_edits(),
        }
    }

    pub fn refresh_latency(&self) -> Option<u32> {
        match self {
            Control::Local(p) => p.refresh_latency(),
            Control::Sandboxed(p) => p.refresh_latency(),
        }
    }

    /// The delay it adds, frames (the engine compensates it).
    pub fn latency(&self) -> u32 {
        match self {
            Control::Local(p) => p.latency(),
            Control::Sandboxed(p) => p.latency(),
        }
    }

    pub fn state(&self) -> Vec<u8> {
        match self {
            Control::Local(p) => p.state(),
            Control::Sandboxed(p) => p.state(),
        }
    }

    pub fn set_state(&self, bytes: &[u8]) -> Result<(), Error> {
        match self {
            Control::Local(p) => p.set_state(bytes),
            Control::Sandboxed(p) => p.set_state(bytes),
        }
    }

    /// Whether it has a window of its own that can be shown: in the app, or in its sandbox
    /// (Windows only: the sandbox's window is a Windows window).
    pub fn has_editor(&self) -> bool {
        match self {
            Control::Local(p) => p.has_editor(),
            Control::Sandboxed(p) => cfg!(windows) && p.has_editor(),
        }
    }

    /// The plug-in run in the app itself (its window opens in the app's own; a sandboxed one's
    /// opens in its sandbox: `SandboxControl::open_editor`).
    pub fn local(&self) -> Option<&Vst3> {
        match self {
            Control::Local(p) => Some(p),
            Control::Sandboxed(_) => None,
        }
    }
}
