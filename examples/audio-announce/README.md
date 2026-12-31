# audio-announce

An automated workflow to create audio visualisation with automated subtitles.

https://github.com/user-attachments/assets/2b6706b8-562d-41fe-97aa-cc8198980001

From the repository root, `just run audio-announce` opens it in the editor with live reload and
`just render audio-announce` writes the full video to a file.
The editor uses FFmpeg with libvpx to cache the ProRes overlay as a transparent WebM on first run.
