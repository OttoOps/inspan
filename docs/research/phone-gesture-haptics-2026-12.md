# Haptic feedback for phone gestures

December 2026, [issue #1602](https://github.com/OttoOps/inspan/issues/1602)

On a slow swipe, a light tap marks the start and a stronger tap marks
the halfway point. Release there to feel a double click as the other
rows move up. The icon, fill and Undo countdown convey the same changes
without vibration. The double click means the action entered the
countdown. A launch can still be cancelled or fail.

## What the platforms offer

The current [Material 3 swipe state](https://developer.android.com/reference/kotlin/androidx/compose/material3/SwipeToDismissBoxState)
distinguishes the target during a swipe from the settled state. The
positional threshold still applies. The older overloads with
`confirmValueChange` are deprecated. The
[Android gesture constants](https://developer.android.com/reference/android/view/HapticFeedbackConstants#GESTURE_START)
cover start and end from API 30 and
[threshold activation and deactivation](https://developer.android.com/reference/android/view/HapticFeedbackConstants#GESTURE_THRESHOLD_ACTIVATE)
from API 34.
[Android's design guidance](https://developer.android.com/develop/ui/views/haptics/haptics-principles)
recommends matching touch feedback to visible changes, keeping frequent
events subtle and emphasizing the target. Inspan uses a half-row threshold
and a two-part release based on phone testing. The guides leave the
threshold distance, cadence and durations open.

[Apple's guidance](https://developer.apple.com/design/human-interface-guidelines/playing-haptics)
distinguishes a selection change, the impact of a view snapping into place
and a notification about an outcome. A pending launch has no outcome yet.
A success pattern at that point would mislead the user.

The [web Vibration API](https://www.w3.org/TR/vibration/) takes durations
and pauses. It exposes no native feedback categories, intensity or waveform
control. The browser may ignore a request. In particular,
[Chromium on Android](https://github.com/chromium/chromium/blob/main/services/device/vibration/android/java/src/org/chromium/device/vibration/VibrationManagerAndroid.java)
uses a timed effect at default amplitude and can classify it as media.
The system touch feedback setting alone may therefore be insufficient.
The board starts with haptics **off**. Turning them on samples a pulse and
stores the choice locally.

## Timing on the board

The durations below are starting points for device testing. A longer request
may feel stronger on some motors. The browser cannot promise that difference.

| Moment | Native analogy | Browser request |
| --- | --- | --- |
| Touch down or ordinary movement | The person may still be scrolling | Quiet |
| Slow swipe takes hold on an eligible Triage row | Android gesture start | 8 ms once at the first directional preview |
| Row travels half its width for Launch, Dismiss or Restore, or a sheet crosses its close distance | Android threshold activation, Apple snap impact | 16 ms when the action becomes ready |
| The finger retreats at least 12 CSS pixels back past that point | Android threshold deactivation | 8 ms once |
| Slow row swipe released while ready | Android gesture end, settling movement | 16 ms, 64 ms pause, 8 ms when the action enters Undo |
| Fast row flick or sheet close | Gesture completion | One 16 ms cue at the threshold or on acceptance if the threshold cue was skipped |
| One or two fingers change views | One selection change | 10 ms after navigation is accepted |
| A tap on the handle closes a sheet | Light impact | 10 ms |
| A tap on Undo cancels the pending operation | Local confirmation | 10 ms only when cancellation succeeds |
| System cancellation, unavailable action, return to the same view, scroll, zoom, edge navigation | No new selection or result | No extra pulse |
| Countdown, network reply or error | Asynchronous status | Quiet, with visible status and accessible announcements |

On a phone, the original fixed 84 CSS pixel threshold put the first two
taps too close together. The row now measures its width at touch down.
The color, threshold tap and release decision all use half that width.
The first horizontal preview must be within the first quarter of the row
and slower than the flick speed of 0.65 CSS pixels per millisecond to get
the light start and two-part release. A flick that skips this preview
gets a single full cue.

Retreat feedback uses a 12-pixel buffer and threshold changes have an
80 ms minimum gap to limit chatter. The action itself disarms as soon
as the finger moves back inside the release point. A new vibration request
can cut off an earlier one, so a quick lift after crossing waits out the
remainder of that 80 ms before starting the double click. Undo is available
immediately. New input, leaving the window or hiding the page cancels
a release pattern that has yet to start.

## Browser and device checks

[Chrome on Android supports vibration and Safari on iOS does not](https://caniuse.com/vibration).
The switch appears only on a phone layout with the API. No hidden form
controls or synthetic clicks simulate feedback on unsupported browsers.
The [activation requirement](https://developer.mozilla.org/en-US/docs/Web/API/Navigator/vibrate)
means that a [first touch may activate the page only at release](https://developer.mozilla.org/en-US/docs/Web/Security/Defenses/User_activation).
In that case a committed row or sheet can still get one cue on release.

Automated tests record requests while driving touch input. They check the
threshold, reversal, jitter, paging, taps, Undo, lack of browser support
and refused requests. For a physical check, use a test board in Android
Chrome and in the installed app. Open **Menu** > **Keyboard shortcuts** >
**Touch gestures** and enable **Haptic feedback**. Slowly drag a test row
left, pause as the red action turns solid halfway across, release and
tap Undo. Compare the light start, full threshold tap and double click
on release to a single quick flick. Repeat for
Launch and Restore. Drag back and check that the retreat gets a tap and
the cancelled release stays quiet. Try two-finger paging and a pinch.
Repeat with the preference off. Check the same visual actions in Safari
on iPhone.
