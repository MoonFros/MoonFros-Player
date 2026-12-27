- Fixed Windows/PC video playback: the picture now renders inside the player again instead of showing only sound with a transparent video area
- PC player: playback controls (picture-in-picture, full screen, speed) are separated from the application window buttons (minimize, maximize, close), and the full-screen X closes only the player back to the movie or series page
- Player overhaul (PC and Android): the video fills its own full-window layer behind the controls, so showing or hiding controls, opening menus, changing aspect or subtitles never clips, moves or resizes the picture
- Fullscreen is separate from controls: on PC, moving the mouse only shows the controls, clicks and seeks never leave fullscreen, and the cursor hides with the controls after a pause
- Aspect modes Fit / Fill / Stretch / Original / Auto / Zoom, with subtitles kept inside the picture
- Picture-in-picture: the small window takes the video's shape and the picture fills it edge to edge, with controls only overlaid on top
- PC missing content: a card grid with checkboxes, Select all and bulk removal behind one confirmation; removing an item from the library never deletes files on disk
- PC library: right-click a movie or series card to Remove from Library, the A-Z browser has its own independent scroll area, and Scan for Changes reports newly added titles
- PC scans use a strict, case-insensitive video whitelist and skip Recycle Bin, system, application-data, temp and cache folders, so audio, subtitles, images, executables, libraries and archives are never imported
- Auto-find metadata: finds matches for movies and series without metadata (AniList for anime, TMDB key for the rest), runs quietly in the background and has an Auto-find button in Settings
- Remove movie and Remove series: a confirmed button on each movie and series page removes the title from the library without deleting files; the new-release popup lists the release notes and download button
- Android player and mobile library: full-screen player with portrait, landscape and auto rotation, gestures, screen lock and touch panels; device-folder browser, MediaStore fallback, Share to and Open With; Version 1.4.0 for Windows and Android (Android version code 1004000)

## Android install help

Android shows "App not installed as package appears to be invalid" for a few different reasons. Use these steps in order:

1. Remove the old app from the phone first. If a test build made on a PC is on the phone, it is signed with a test key, and Android will not put a release build over it. Uninstall MoonFros Player, then install this APK. Do this only once. 1.3.0 and 1.4.0 use the same release key, so later updates install over the new copy.
2. Download the APK again. A download that stops early gives this error. Compare the file size (about 22 MB) with the size on this page, and compare the SHA-256 with `SHA256SUMS.txt`.
3. Allow installs from the app or browser that holds the file, when Android asks.
4. If Play Protect shows a warning, choose "Install anyway" or "More details".
5. The APK needs a 64-bit ARM phone (almost all phones since 2017) and Android 7.0 or newer.
