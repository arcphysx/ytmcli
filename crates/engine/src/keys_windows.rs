//! The media keys of Windows, and the music in its volume panel and lock screen.
//!
//! Windows hands both to programs with a window. This one is never visible.

use super::{NOBODY, Shown};
use crate::{player::Event, youtube::Library};
use std::{
    sync::{Arc, mpsc::Sender},
    thread,
};
use windows::{
    Foundation::{TimeSpan, TypedEventHandler, Uri},
    Media::{
        MediaPlaybackStatus, MediaPlaybackType, PlaybackPositionChangeRequestedEventArgs as PositionWanted,
        SystemMediaTransportControls, SystemMediaTransportControlsButton as Button,
        SystemMediaTransportControlsButtonPressedEventArgs as ButtonPressed,
        SystemMediaTransportControlsTimelineProperties as Timeline,
    },
    Storage::Streams::RandomAccessStreamReference,
    Win32::{
        System::WinRT::ISystemMediaTransportControlsInterop,
        UI::WindowsAndMessaging::{
            CreateWindowExW, DispatchMessageW, GetMessageW, MSG, WINDOW_EX_STYLE, WS_OVERLAPPED,
        },
    },
    core::{HSTRING, Ref, Result, factory, w},
};
use ytmcli_protocol::{Command, Player};

/// Windows counts in steps of 100 nanoseconds.
const SECOND: f64 = 1e7;

pub struct Keys {
    controls: Option<SystemMediaTransportControls>,
}

/// Tells the system what is playing.
pub struct Display {
    controls: Option<SystemMediaTransportControls>,
    shown: Shown,
}

impl Keys {
    /// The window belongs to this thread, so [`Self::run`] has to follow in the same one.
    pub fn new(player: Sender<Event>, _: Arc<dyn Library>) -> Self {
        let controls = controls(&player);
        if let Err(error) = &controls {
            eprintln!("the media keys do not work here: {error}");
        }
        Self { controls: controls.ok() }
    }

    pub fn display(&self) -> Display {
        Display { controls: self.controls.clone(), shown: Shown::new(&Player::default()) }
    }

    /// Waits for keys, until the program ends.
    pub fn run(self) -> ! {
        let mut message = MSG::default();
        // SAFETY: Windows fills in the message, and nothing else uses it.
        while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
            unsafe { DispatchMessageW(&message) };
        }
        loop {
            thread::park();
        }
    }
}

fn controls(player: &Sender<Event>) -> Result<SystemMediaTransportControls> {
    let (name, style) = (w!("ytmcli"), WINDOW_EX_STYLE::default());
    // SAFETY: The window is one of Windows' own kinds, so it needs no code from here.
    let window =
        unsafe { CreateWindowExW(style, w!("STATIC"), name, WS_OVERLAPPED, 0, 0, 0, 0, None, None, None, None) }?;
    let windows = factory::<SystemMediaTransportControls, ISystemMediaTransportControlsInterop>()?;
    // SAFETY: The window stays until the program ends.
    let controls: SystemMediaTransportControls = unsafe { windows.GetForWindow(window) }?;
    controls.SetIsPlayEnabled(true)?;
    controls.SetIsPauseEnabled(true)?;
    controls.SetIsStopEnabled(true)?;
    controls.SetIsNextEnabled(true)?;
    controls.SetIsPreviousEnabled(true)?;
    controls.SetIsEnabled(false)?;

    let send = |player: &Sender<Event>, command| {
        let _ = player.send(Event::Command { client: NOBODY, id: 0, command });
    };
    let keys = player.clone();
    controls.ButtonPressed(&TypedEventHandler::new(move |_, pressed: Ref<'_, ButtonPressed>| {
        match pressed.ok()?.Button()? {
            Button::Play => send(&keys, Command::Play),
            Button::Pause | Button::Stop => send(&keys, Command::Pause),
            Button::Next => send(&keys, Command::Next),
            Button::Previous => send(&keys, Command::Previous),
            _ => {}
        }
        Ok(())
    }))?;
    let bar = player.clone();
    controls.PlaybackPositionChangeRequested(&TypedEventHandler::new(move |_, wanted: Ref<'_, PositionWanted>| {
        send(&bar, Command::SeekTo(wanted.ok()?.RequestedPlaybackPosition()?.Duration as f64 / SECOND));
        Ok(())
    }))?;
    Ok(controls)
}

impl Display {
    pub fn show(&mut self, player: &Player) {
        let shown = Shown::new(player);
        if !shown.is_news(&self.shown) {
            return;
        }
        let is_other_song = shown.track != self.shown.track;
        self.shown = shown;
        if let Some(controls) = &self.controls
            && let Err(error) = self.update(controls, is_other_song)
        {
            eprintln!("Windows does not show the song: {error}");
        }
    }

    fn update(&self, controls: &SystemMediaTransportControls, is_other_song: bool) -> Result<()> {
        let Some(track) = &self.shown.track else { return controls.SetIsEnabled(false) };
        controls.SetIsEnabled(true)?;
        if is_other_song {
            let panel = controls.DisplayUpdater()?;
            panel.ClearAll()?;
            panel.SetType(MediaPlaybackType::Music)?;
            let about = panel.MusicProperties()?;
            about.SetTitle(&HSTRING::from(&track.title))?;
            about.SetArtist(&HSTRING::from(&track.artist))?;
            about.SetAlbumTitle(&HSTRING::from(&track.album))?;
            // Windows gets the picture itself. Without one, the song is still worth showing.
            if let Ok(address) = Uri::CreateUri(&HSTRING::from(self.shown.cover())) {
                panel.SetThumbnail(&RandomAccessStreamReference::CreateFromUri(&address)?)?;
            }
            panel.Update()?;
        }
        let is_playing = self.shown.is_playing;
        controls.SetPlaybackStatus(if is_playing {
            MediaPlaybackStatus::Playing
        } else {
            MediaPlaybackStatus::Paused
        })?;
        let time = |seconds: f64| TimeSpan { Duration: (seconds * SECOND) as i64 };
        let bar = Timeline::new()?;
        bar.SetEndTime(time(self.shown.duration))?;
        bar.SetMaxSeekTime(time(self.shown.duration))?;
        bar.SetPosition(time(self.shown.position().min(self.shown.duration)))?;
        controls.UpdateTimelineProperties(&bar)
    }
}
