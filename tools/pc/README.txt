flyback, a program for a PC with Linux, beside a Raspberry Pi with Flyback. It
needs nothing installed to start; copy it to a folder of your PATH,
~/.local/bin for example.

  flyback update   brings new versions: flyback update send FILE ... ADDRESS,
                   and tells what the device has to say:
                   flyback update log ADDRESS
  flyback app      for apps of your own: flyback app new FOLDER, and then
                   docs/apps.md in the source; needs Rust
  flyback mcp      lets an AI see and control it; needs ssh and sftp (OpenSSH)
  flyback record   makes videos of what it shows and plays; needs ssh and ffmpeg

ADDRESS is what the device shows after its start. For the last two the PC has
to be let in first: "ssh pair" at the device, then "ssh ADDRESS".
flyback help tells more.

Until version 0.2.0 these were four programs:
beam-update, beam-app, beam-mcp, beam-record.
Whoever has scripts or settings with these names copies the links beside
flyback, too (cp -P): they go on as before, until version 1.0.

How to use it, and the source: https://github.com/tangowerk/flyback-meridian

Free software under the GPL-3.0 (gpl-3.0.txt), without any warranty. What is by
others is in licenses.txt and licenses-rust-library.html.
