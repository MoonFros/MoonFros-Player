- Player overhaul (PC and Android): the video now fills its own full-window layer behind the controls, so showing or hiding controls, opening menus, changing aspect or subtitles never clips, moves or resizes the picture
- Fullscreen is now separate from controls: on PC, moving the mouse only shows the controls, clicks and seeks never leave fullscreen, and the cursor hides with the controls after a pause
- Aspect modes Fit / Fill / Stretch / Original / Auto / Zoom, with subtitles kept inside the picture
- Picture-in-picture: the small window takes the video's shape and the picture fills it edge to edge, like the phone player; controls only overlay it and never move the picture
- Android player: plays full screen at once (no fullscreen button, no size jump), supports portrait, landscape and auto rotation, a rotation toggle and a remembered choice
- Android gestures: single tap for controls, double tap left/right to seek with an on-screen counter, swipe to seek, swipe for volume and brightness, long press for 2x speed, and a screen lock with a clear unlock button
- Android player panels: touch-friendly sheets for audio, subtitles (size, colour, outline, position, external file), speed presets, aspect, video fixes, bookmarks, playback info and player settings
- Mobile library is now your device folders: open a folder and walk into sub-folders to pick a video, like a file manager; Home still arranges the found videos and series in rows
- MediaStore fallback now works: the app asks for the video library permission on Android 10+ (video permission on Android 13+, storage permission on older versions); saying no still scans the picked folder
- Share to and Open With: send a video from another app to MoonFros Player, or share the video that is playing
- Auto-find metadata: searches matches for movies and series that have no metadata yet (AniList for anime, TMDB key for the rest), runs quietly in the background and has an Auto-find button in Settings
- Remove movie and Remove series: a confirmed button on each movie and series page removes the title from the library; files on disk are never deleted and a later scan can add them again
- Library status cleanup: missing files, missing folders and disconnected drives are announced once, resolved items leave the active list, and handled new-file notices stay gone after a restart
- PC scans ignore files that are not videos, and old non-video rows are removed from the library without touching files
- Updates: a new-release popup shows the version, the change list from the release notes and the download button; "Later" is remembered and Android opens the APK link in the browser
- Version 1.4.0 for Windows and Android (Android version code 1004000)

## Android install help

Android shows "App not installed as package appears to be invalid" for a few different reasons. Use these steps in order:

1. Remove the old app from the phone first. If a test build made on a PC is on the phone, it is signed with a test key, and Android will not put a release build over it. Uninstall MoonFros Player, then install this APK. Do this only once. 1.3.0 and 1.4.0 use the same release key, so later updates install over the new copy.
2. Download the APK again. A download that stops early gives this error. Compare the file size (about 22 MB) with the size on this page, and compare the SHA-256 with `SHA256SUMS.txt`.
3. Allow installs from the app or browser that holds the file, when Android asks.
4. If Play Protect shows a warning, choose "Install anyway" or "More details".
5. The APK needs a 64-bit ARM phone (almost all phones since 2017) and Android 7.0 or newer.
