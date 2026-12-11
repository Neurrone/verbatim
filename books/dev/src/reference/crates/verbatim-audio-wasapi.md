# verbatim-audio-wasapi

The WASAPI implementation of [verbatim-audio](verbatim-audio.md)'s
`AudioDevice` seam (decisions D5 and D17), which the mixer writes to. It
is a separate crate so that the mixer, and everything coded against it,
carries no Windows dependency.

Public API: `mixer(recorder)`, a `MixerBuilder` on the WASAPI device,
whose device notices write their `device` lines to `recorder`;
`WasapiEvents`, the device's `DeviceEvents` (its wake event); and `WasapiDevice`,
constructed with `new(&events, recorder)`, which opens nothing. The mixer's audio
thread makes the device and calls `open`, so COM, the MMCSS registration
and the stream live on that thread, and the device is dropped there. The
device is not `Send`, so one made on another thread does not compile as
the mixer's (a `compile_fail` doctest on `WasapiDevice`).

Implementation notes: an event-driven shared-mode stream on the default
render endpoint (console role), in the endpoint's own mix rate and
channel layout (the mix format's channel mask is kept) as 32-bit float.
The mixer converts every source to that format, so the stream needs no
further conversion. The requested buffer is about 40 ms; the mixer
counts underruns to check it is not too small. COM is initialized on the
audio thread as MTA, tolerating `RPC_E_CHANGED_MODE`, and the audio
thread is registered with the Multimedia Class Scheduler Service as a
"Pro Audio" task (`prioritize_role` with `ThreadPriority::ProAudio`, the
scheduling policy of `verbatim_process::scheduling`), so it is scheduled
ahead of ordinary work while Verbatim or the system is busy. The stream
keeps whether it is started (`Stream.running`), its own Windows object's
state, which `start` reads to start it once and `wait` to choose the
handles it waits on; the mixer's `Device` is its own record of what it
asked, and neither judges the other's.

`queued_frames` is the stream's current padding, `write` copies into the
render buffer, `start` starts the stream, and `stop` issues Stop plus
Reset to discard everything queued, which is how speech interruption
sounds instant. `wait` blocks on the stream's render event and a wake
event that the mixer's `Waker` signals: every producer sets it after
each push to the mixer, one `SetEvent`. `WasapiEvents::signal` makes another Windows
auto-reset event for the mixer's other threads (a producer's room, the
delivery thread, the WAV tap's writer), whose set stays until the next
wait takes it, so no wake is lost. A wait Windows answers `WAIT_FAILED`
is returned as an `AudioError::Device` with Windows' error, never taken
for a wake. When Windows cannot make one, the
error is the mixer's, which then does not build, so no thread ever waits
on a lock in its place. `clock_position` reads the
stream's `IAudioClock` position, converted to frames, and how long ago it
was taken, from the performance counter's value the position carries; a
frequency of zero from either clock gives no reading.

Recovery. An `IMMNotificationClient`, registered once with the device
enumerator on the audio thread, passes Windows' endpoint notifications
to the device's `DeviceNotices` (see [verbatim-audio](verbatim-audio.md)):
a default render device change (console role) as `DefaultChanged`, and a
device added or changed to the active state as `Available`, not filtered
by data flow, since that would take a call into the enumerator from the
callback, and an arrival costs a reopen only while an open has failed;
and a device's property change as `PropertyChanged`, which costs a
reopen only while the device's format is refused.
`needs_reopen` reports the notices, and every notice signals the wait's
event, so an arrival costs the audio thread one pass while a device is
open. Any failure of the stream (an unplugged
headset reports `AUDCLNT_E_DEVICE_INVALIDATED`) is an error the mixer
also answers by reopening.

When no stream can be opened, `open` returns the error, and the mixer
plays real-time silence in the device's place until `needs_reopen` asks.
A stream opened in a format the mixer cannot play is `refuse`d: it is
closed, and the device asks for another open when Windows reports the
default device changing, a device arriving, or a device's properties
changing (`OnPropertyValueChanged`, the only notification changing a
device's format in place raises), one open per notice and never at a
deadline, so a format that stays too large is not tried again and again;
`open_failed` answers from the notices.
What the next open waits for depends on the failure (`open_failure`):
when the system has no render device (`GetDefaultAudioEndpoint` returns
`E_NOTFOUND`), only a notification, with no timer. Any other failure can
come from a device that is still there, and Windows sends no
notification when such a failure clears, so the device also asks a
second later, and `wait` ends by then. That covers an active device
refusing the stream, such as another program holding it in exclusive
mode (`AUDCLNT_E_DEVICE_IN_USE`, whose release raises no
notification), the
audio service not running, or a resource the engine lacked. It covers
`AUDCLNT_E_DEVICE_INVALIDATED` too, which reports a device reconfigured
in place as well as one that went away: changing the default device's
format failed an open made while the engine reconfigured, and Windows
raised only property changes, none after that open returned. A device
removed during an open that fails with it costs one more open a second
later, which asks for the default device afresh: it reaches the new
default, or gets `E_NOTFOUND` and then waits for a notification with no
timer, so nothing is tried again and again while no device exists. A
failure also waits for the deadline when the notification client could
not be registered. The mixer reopens with its shared state unlocked, so
speech is never held up behind the device.
