//! The media keys, headphone buttons, Touch Bar and Control Center of macOS.
//!
//! The system hands these to one app at a time. It takes any program for an app
//! that has an application object, runs its main loop, and says what it plays.

use super::{NOBODY, Shown};
use crate::{player::Event, youtube::Library};
use block2::RcBlock;
use dispatch2::DispatchQueue;
use objc2::{AllocAnyThread, MainThreadMarker, rc::Retained, runtime::AnyObject};
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy, NSImage};
use objc2_core_foundation::CGSize;
use objc2_foundation::{NSData, NSDictionary, NSNumber, NSString};
use objc2_media_player::{
    MPChangePlaybackPositionCommandEvent, MPMediaItemArtwork, MPMediaItemPropertyAlbumTitle, MPMediaItemPropertyArtist,
    MPMediaItemPropertyArtwork, MPMediaItemPropertyPlaybackDuration, MPMediaItemPropertyTitle, MPNowPlayingInfoCenter,
    MPNowPlayingInfoPropertyElapsedPlaybackTime, MPNowPlayingInfoPropertyPlaybackRate, MPNowPlayingPlaybackState,
    MPRemoteCommand, MPRemoteCommandCenter, MPRemoteCommandEvent, MPRemoteCommandHandlerStatus,
};
use std::{
    cell::RefCell,
    ptr::NonNull,
    sync::{Arc, mpsc::Sender},
    thread,
};
use ytmcli_protocol::{Command, Player};

pub struct Keys {
    player: Sender<Event>,
    library: Arc<dyn Library>,
}

/// Tells the system what is playing.
pub struct Display {
    library: Arc<dyn Library>,
    shown: Shown,
}

#[derive(Default)]
struct Screen {
    shown: Option<Shown>,
    /// The picture, and the address that it came from.
    picture: Option<(String, Retained<MPMediaItemArtwork>)>,
}

thread_local! {
    /// Only the main thread may talk to the system about this.
    static SCREEN: RefCell<Screen> = RefCell::default();
}

impl Keys {
    pub fn new(player: Sender<Event>, library: Arc<dyn Library>) -> Self {
        Self { player, library }
    }

    pub fn display(&self) -> Display {
        Display { library: self.library.clone(), shown: Shown::new(&Player::default()) }
    }

    /// Waits for keys, until the program ends.
    pub fn run(self) -> ! {
        let main_thread = MainThreadMarker::new().expect("the keys belong to the main thread");
        let application = NSApplication::sharedApplication(main_thread);
        // No Dock icon and no menu.
        application.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
        self.listen();
        application.run();
        std::process::exit(0)
    }

    fn listen(&self) {
        // SAFETY: These are plain getters, called on the main thread.
        let (center, commands) = unsafe {
            let center = MPRemoteCommandCenter::sharedCommandCenter();
            let commands = [
                (center.playCommand(), Command::Play),
                (center.pauseCommand(), Command::Pause),
                (center.togglePlayPauseCommand(), Command::Toggle),
                (center.nextTrackCommand(), Command::Next),
                (center.previousTrackCommand(), Command::Previous),
            ];
            (center, commands)
        };
        for (key, command) in commands {
            self.listen_to(&key, move |_| command.clone());
        }
        // SAFETY: As above.
        let slider = unsafe { center.changePlaybackPositionCommand() };
        self.listen_to(&slider, |event| {
            let event = event.downcast_ref::<MPChangePlaybackPositionCommandEvent>();
            // SAFETY: As above.
            Command::SeekTo(event.map(|event| unsafe { event.positionTime() }).unwrap_or_default())
        });
    }

    fn listen_to(&self, key: &MPRemoteCommand, command: impl Fn(&MPRemoteCommandEvent) -> Command + 'static) {
        let player = self.player.clone();
        let handler = RcBlock::new(move |event: NonNull<MPRemoteCommandEvent>| {
            // SAFETY: The system keeps the event alive while it calls this.
            let command = command(unsafe { event.as_ref() });
            let _ = player.send(Event::Command { client: NOBODY, id: 0, command });
            MPRemoteCommandHandlerStatus::Success
        });
        // SAFETY: The handler has the right type and only sends a message.
        unsafe {
            key.setEnabled(true);
            key.addTargetWithHandler(&handler);
        }
    }
}

impl Display {
    pub fn show(&mut self, player: &Player) {
        let shown = Shown::new(player);
        if !shown.is_news(&self.shown) {
            return;
        }
        if !shown.cover().is_empty() && sized(shown.cover()) != sized(self.shown.cover()) {
            let (library, cover) = (self.library.clone(), sized(shown.cover()));
            thread::spawn(move || {
                if let Ok(picture) = library.part(&cover) {
                    DispatchQueue::main().exec_async(move || show_picture(cover, &picture));
                }
            });
        }
        self.shown = shown.clone();
        DispatchQueue::main().exec_async(move || {
            SCREEN.with_borrow_mut(|screen| {
                screen.shown = Some(shown);
                screen.update();
            });
        });
    }
}

/// The address of the same picture, as small as it is shown. Lists have pictures
/// of several sizes, and a large one stays in memory with all of its pixels.
fn sized(address: &str) -> String {
    match address.rsplit_once('=') {
        Some((picture, _)) if picture.contains(".googleusercontent.com/") => format!("{picture}=w320-h320-l90-rj"),
        _ => address.into(),
    }
}

fn show_picture(address: String, picture: &[u8]) {
    let Some(image) = NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(picture)) else { return };
    let size = image.size();
    let handler = RcBlock::new(move |_: CGSize| {
        NonNull::new(Retained::autorelease_ptr(image.clone())).expect("an image is never null")
    });
    // SAFETY: The handler returns the image that it keeps, whatever thread asks.
    let picture =
        unsafe { MPMediaItemArtwork::initWithBoundsSize_requestHandler(MPMediaItemArtwork::alloc(), size, &handler) };
    SCREEN.with_borrow_mut(|screen| {
        screen.picture = Some((address, picture));
        screen.update();
    });
}

impl Screen {
    fn update(&self) {
        let Some(shown) = &self.shown else { return };
        let Some(track) = &shown.track else { return };
        let mut facts: Vec<(&NSString, Retained<AnyObject>)> = Vec::new();
        let number = |number: f64| Retained::<AnyObject>::from(NSNumber::new_f64(number));
        let text = |text: &str| Retained::<AnyObject>::from(NSString::from_str(text));
        // SAFETY: These are constants of the system.
        unsafe {
            facts.push((MPMediaItemPropertyTitle, text(&track.title)));
            facts.push((MPMediaItemPropertyArtist, text(&track.artist)));
            facts.push((MPMediaItemPropertyAlbumTitle, text(&track.album)));
            facts.push((MPMediaItemPropertyPlaybackDuration, number(shown.duration)));
            facts.push((MPNowPlayingInfoPropertyElapsedPlaybackTime, number(shown.position())));
            facts.push((MPNowPlayingInfoPropertyPlaybackRate, number(if shown.is_playing { 1.0 } else { 0.0 })));
            if let Some((_, picture)) = self.picture.as_ref().filter(|(address, _)| *address == sized(shown.cover())) {
                facts.push((MPMediaItemPropertyArtwork, picture.clone().into()));
            }
        }
        let (keys, values): (Vec<_>, Vec<_>) = facts.iter().map(|(key, value)| (*key, &**value)).unzip();
        let facts = NSDictionary::from_slices(&keys, &values);
        let state =
            if shown.is_playing { MPNowPlayingPlaybackState::Playing } else { MPNowPlayingPlaybackState::Paused };
        // SAFETY: Every key has a value of the type that the system expects.
        unsafe {
            let center = MPNowPlayingInfoCenter::defaultCenter();
            center.setNowPlayingInfo(Some(&facts));
            center.setPlaybackState(state);
        }
    }
}
