//! What the application listens to: terminal output, the link channel, window scale and keys.

use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};

use iced::futures::channel::mpsc::UnboundedReceiver;
use iced::futures::{Stream, StreamExt, stream};
use iced::keyboard::{self, key::Named};
use iced::{Event, Subscription, window};

use super::resize::ResizeMessage;
use super::links::LinkMessage;
use super::slots::SlotMessage;
use super::window_frame::WindowMessage;
use super::{App, Message};
use crate::look::Theme;

/// Hands the event channel to the subscription that drains it.
#[derive(Clone)]
pub(super) struct Events<T>(Arc<Mutex<Option<UnboundedReceiver<T>>>>);

impl<T> Events<T> {
    pub(super) fn new(receiver: UnboundedReceiver<T>) -> Self {
        Self(Arc::new(Mutex::new(Some(receiver))))
    }

    /// What has arrived, for tests, where no subscription drains the channel.
    #[cfg(test)]
    pub(super) fn arrived(&self) -> Vec<T> {
        let mut receiver = self.0.lock().expect("events");
        let receiver = receiver.as_mut().expect("the channel");
        std::iter::from_fn(|| receiver.try_recv().ok()).collect()
    }
}

impl<T> Hash for Events<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        Arc::as_ptr(&self.0).hash(state);
    }
}

fn event_stream<T: Send + 'static>(events: &Events<T>) -> impl Stream<Item = T> + use<T> {
    let receiver = events.0.lock().ok().and_then(|mut receiver| receiver.take());
    stream::iter(receiver).flatten()
}

/// How often the times of working and waiting terminals are drawn again.
const TICK: std::time::Duration = std::time::Duration::from_secs(1);

/// A message every [`TICK`], from a thread that ends once nobody listens.
fn ticks() -> impl Stream<Item = Message> {
    let (sender, receiver) = iced::futures::channel::mpsc::unbounded();
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(TICK);
            if sender.unbounded_send(Message::Tick).is_err() {
                return;
            }
        }
    });
    receiver
}

impl App {
    pub fn subscription(&self) -> Subscription<Message> {
        let terminals = Subscription::run_with(self.events.clone(), event_stream).map(Message::Terminal);
        let links = Subscription::run_with(self.link_events.clone(), event_stream).map(|event| Message::Link(LinkMessage::Event(event)));
        let usage = Subscription::run_with(self.usage_events.clone(), event_stream).map(Message::Usage);
        // Only a terminal that works or asks shows for how long, and a transfer how far it is;
        // without one the window rests.
        let counting = self.workspaces.iter().flat_map(|workspace| workspace.tabs.iter().flat_map(|tabs| tabs.iter())).any(|tab| tab.busy || tab.waits()) || self.copying();
        let ticks = if counting { Subscription::run(ticks) } else { Subscription::none() };
        let links = Subscription::batch([links, usage, ticks]);
        let scale = iced::event::listen_with(|event, _, _| match event {
            Event::Window(window::Event::Rescaled(scale)) => Some(Message::ScaleChanged(scale)),
            _ => None,
        });
        // While a divider is dragged, the cursor is followed across the whole window.
        let drag = if self.dragging() {
            iced::event::listen_with(|event, _, _| match event {
                Event::Mouse(iced::mouse::Event::CursorMoved { position }) => Some(Message::Resize(ResizeMessage::Move(position.x))),
                Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left)) => Some(Message::Resize(ResizeMessage::End)),
                _ => None,
            })
        } else {
            Subscription::none()
        };
        // Shift makes the workspaces handles; a dragged one lands where the button comes up.
        let shift = iced::event::listen_with(|event, _, _| match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => Some(Message::Slots(SlotMessage::Shift(modifiers.shift()))),
            // A Shift let go in another window is never heard of.
            Event::Window(window::Event::Unfocused) => Some(Message::Slots(SlotMessage::Shift(false))),
            _ => None,
        });
        let slots = if self.dragging_slot() {
            let drop = iced::event::listen_with(|event, _, _| match event {
                Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left)) => Some(Message::Slots(SlotMessage::Drop)),
                _ => None,
            });
            Subscription::batch([shift, drop])
        } else {
            shift
        };
        let drag = Subscription::batch([drag, slots]);
        // The window closes only once the user had a chance to keep its terminals.
        let closing = window::close_requests().map(|_| Message::Window(WindowMessage::CloseRequested));
        // The maximize button shows whether the window is, which the system may change.
        let resized = if self.own_frame() {
            iced::event::listen_with(|event, _, _| match event {
                Event::Window(window::Event::Resized(_)) => Some(Message::Window(WindowMessage::Resized)),
                _ => None,
            })
        } else {
            Subscription::none()
        };
        let confirm = if self.window.confirming_close {
            iced::event::listen_with(|event, _, _| match event {
                Event::Keyboard(keyboard::Event::KeyPressed { key: keyboard::Key::Named(Named::Enter), .. }) => Some(Message::Window(WindowMessage::ConfirmClose)),
                _ => None,
            })
        } else {
            Subscription::none()
        };
        let desktop = if self.theme == Theme::System {
            iced::event::listen_with(|event, _, _| matches!(event, Event::Window(window::Event::Focused)).then_some(Message::AskDesktop))
        } else {
            Subscription::none()
        };
        let drag = Subscription::batch([drag, closing, resized, confirm, desktop]);
        if self.keyboard_is_free() {
            return Subscription::batch([terminals, links, scale, drag]);
        }
        // Input widgets swallow these keys, so listen before they do.
        let keys = iced::event::listen_with(|event, _, _| match event {
            Event::Keyboard(keyboard::Event::KeyPressed { key: keyboard::Key::Named(key), modifiers, repeat, .. }) => match key {
                // Held down in one window, it must not agree to what the next one asks.
                Named::Enter if repeat => None,
                Named::Escape => Some(Message::Escape),
                Named::Enter => Some(Message::Enter { run: modifiers.control() }),
                Named::Tab => Some(Message::CompletePath),
                Named::ArrowUp => Some(Message::StepSelection(-1)),
                Named::ArrowDown => Some(Message::StepSelection(1)),
                _ => None,
            },
            _ => None,
        });
        Subscription::batch([terminals, links, scale, drag, keys])
    }
}
