//! The WebBridge's port in the browser: the AudioWorkletNode's message port (the page's
//! `new AudioWorkletNode(ctx, 'ripple-engine', ...)`, made as engine.js `startNow` makes it;
//! the shell makes the node and hands its port here).

use crate::web::{Incoming, Outgoing, Port};
use crate::{Audio, Take};
use js_sys::{Array, Float32Array, Float64Array, Object, Reflect, JSON};
use std::cell::RefCell;
use std::rc::Rc;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{MessageEvent, MessagePort};

/// The worklet node's port, and what came back through it.
pub struct WorkletPort {
    port: MessagePort,
    inbox: Rc<RefCell<Vec<Incoming>>>,
    /// The audio clock (the context's currentTime), read by the shell.
    clock: Box<dyn Fn() -> f64>,
    _on_message: Closure<dyn FnMut(MessageEvent)>,
}

fn get(v: &JsValue, k: &str) -> JsValue {
    Reflect::get(v, &JsValue::from_str(k)).unwrap_or(JsValue::UNDEFINED)
}

fn incoming(data: &JsValue) -> Incoming {
    let kind = get(data, "type").as_string().unwrap_or_default();
    match kind.as_str() {
        "status" => Incoming::Status(Float64Array::new(&get(data, "s")).to_vec()),
        "sample" => Incoming::Sample {
            reference: get(data, "ref").as_f64().unwrap_or(0.0) as u32,
            id: get(data, "id").as_f64().unwrap_or(0.0) as u32,
        },
        "takes" => {
            let list: Array = get(data, "takes").unchecked_into();
            Incoming::Takes(
                list.iter()
                    .map(|t| Take {
                        lane: get(&t, "track").as_f64().unwrap_or(0.0) as usize,
                        start: get(&t, "start").as_f64().unwrap_or(0.0) as u64,
                        audio: Audio {
                            left: Float32Array::new(&get(&t, "left")).to_vec(),
                            right: Float32Array::new(&get(&t, "right")).to_vec(),
                        },
                    })
                    .collect(),
            )
        }
        _ => {
            let text = JSON::stringify(data)
                .ok()
                .and_then(|s| s.as_string())
                .unwrap_or_default();
            Incoming::Other(serde_json::from_str(&text).unwrap_or_default())
        }
    }
}

impl WorkletPort {
    /// The node's port (`node.port`) and the audio clock (`() => ctx.currentTime`).
    pub fn new(port: MessagePort, clock: Box<dyn Fn() -> f64>) -> Self {
        let inbox: Rc<RefCell<Vec<Incoming>>> = Default::default();
        let to = inbox.clone();
        let on_message = Closure::<dyn FnMut(MessageEvent)>::new(move |e: MessageEvent| {
            to.borrow_mut().push(incoming(&e.data()));
        });
        port.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
        WorkletPort {
            port,
            inbox,
            clock,
            _on_message: on_message,
        }
    }
}

impl Port for WorkletPort {
    fn post(&mut self, m: Outgoing) {
        let set = |o: &Object, k: &str, v: &JsValue| {
            let _ = Reflect::set(o, &JsValue::from_str(k), v);
        };
        match m {
            Outgoing::Batch(list) => {
                let msg = Object::new();
                if list.len() == 1 {
                    let text = list[0].to_string();
                    let one = JSON::parse(&text).unwrap_or(JsValue::NULL);
                    let _ = self.port.post_message(&one);
                    return;
                }
                set(&msg, "type", &JsValue::from_str("batch"));
                set(
                    &msg,
                    "json",
                    &JsValue::from_str(&serde_json::Value::Array(list).to_string()),
                );
                let _ = self.port.post_message(&msg);
            }
            Outgoing::Sample {
                reference,
                left,
                right,
            } => {
                let msg = Object::new();
                let (l, r) = (
                    Float32Array::from(&left[..]),
                    Float32Array::from(&right[..]),
                );
                set(&msg, "type", &JsValue::from_str("sample"));
                set(&msg, "ref", &JsValue::from_f64(reference as f64));
                set(&msg, "left", &l);
                set(&msg, "right", &r);
                set(&msg, "now", &JsValue::TRUE);
                let transfer = Array::of2(&l.buffer(), &r.buffer());
                let _ = self.port.post_message_with_transferable(&msg, &transfer);
            }
            Outgoing::StatusBack(s) => {
                let msg = Object::new();
                let a = Float64Array::from(&s[..]);
                set(&msg, "type", &JsValue::from_str("status-back"));
                set(&msg, "s", &a);
                let transfer = Array::of1(&a.buffer());
                let _ = self.port.post_message_with_transferable(&msg, &transfer);
            }
        }
    }
    fn receive(&mut self) -> Vec<Incoming> {
        std::mem::take(&mut *self.inbox.borrow_mut())
    }
    fn now(&self) -> f64 {
        (self.clock)()
    }
}
