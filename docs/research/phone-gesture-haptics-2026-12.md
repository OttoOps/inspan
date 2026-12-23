# Haptic feedback for phone gestures

December 2026, [issue #1602](https://github.com/OttoOps/inspan/issues/1602)

Use a brief pulse to answer one question during a drag. If I let go now,
will something happen? A pulse at the threshold gives the user time to
reverse course. The existing icon, fill and countdown still carry the
meaning of the action.

## What the platforms offer

Android has distinct events for crossing a release threshold and moving
back under it. It also has events for stepping between choices, completing
a gesture and confirming a result. See
[HapticFeedbackConstants](https://developer.android.com/reference/android/view/HapticFeedbackConstants#GESTURE_THRESHOLD_ACTIVATE).
[Android's design guidance](https://developer.android.com/develop/ui/views/haptics/haptics-principles)
favors discrete, synchronized feedback and warns that a timed vibration
can ring on after the command ends.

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
| Touch down, direction lock, ordinary movement | The person may still be scrolling | Quiet |
| Row reaches Launch, Dismiss or Restore, or a sheet crosses its close distance | Android threshold activation, Apple snap impact | 16 ms at the release point |
| The finger retreats at least 12 CSS pixels back past that point | Android threshold deactivation | 8 ms once |
| Release after the ready cue | The action was already indicated | Quiet |
| A fast row flick commits before the ready cue | Gesture completion | 16 ms on accepted release |
| One or two fingers change views | One selection change | 10 ms after navigation is accepted |
| A tap on the handle closes a sheet | Light impact | 10 ms |
| A tap on Undo cancels the pending operation | Local confirmation | 10 ms only when cancellation succeeds |
| System cancellation, unavailable action, return to the same view, scroll, zoom, edge navigation | No new selection or result | No extra pulse |
| Countdown, network reply or error | Asynchronous status | Quiet, with visible status and accessible announcements |

The 12-pixel buffer and an 80 ms minimum gap between signals on a drag
limit chatter around the boundary. They affect feedback only. The action
disarms as soon as the finger moves back inside the release point.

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
**Touch gestures** and enable **Haptic feedback**. Compare a slow drag,
a retreat and a quick flick. Try the two-finger page change and a pinch.
Check that the ready cue is distinct, the retreat is perceptible, and
neither feels like a notification. Repeat after switching the preference
off. Check the same visual actions in Safari on iPhone.
