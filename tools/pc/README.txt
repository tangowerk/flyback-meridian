Programs for a PC with Linux beside a luneo-beam. They need nothing installed
to start; copy them to a folder of your PATH, ~/.local/bin for example.

  beam-update   brings new versions: beam-update send FILE ... ADDRESS,
                and tells what the device has to say: beam-update log ADDRESS
  beam-app      for apps of your own: beam-app new FOLDER, and then docs/apps.md
                in the source; needs Rust
  beam-mcp      lets an AI see and control it; needs ssh and sftp (OpenSSH)
  beam-record   makes videos of what it shows and plays; needs ssh and ffmpeg

ADDRESS is what the device shows after its start. For beam-mcp and beam-record
the PC has to be let in first: "ssh pair" at the device, then "ssh ADDRESS".

How to use them, and the source: https://github.com/tangowerk/luneo-beam

Free software under the GPL-3.0 (gpl-3.0.txt), without any warranty. What is by
others is in licenses.txt and licenses-rust-library.html.
