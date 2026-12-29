# Changes

What a user notices, by version, with the newest first. `./do release build` of yannt-ws takes the part of a version for its release notes.

## 0.1.0 (not released)

The first version.

- A command and a host in Rust and in Python, with one set of plugins: general formats, containers and codecs, and hunting for files inside others.
- cpio archives, in all five variants: `#ns+cpio:/etc/hostname` is a file in an initramfs, also where that is several archives one after another.
- The wheel has the plugins in it. Packages of others can bring more, with entry points.
- pparse finds plugins that lie beside it without being told.
- pparse-view shows a file in a terminal, in VS Code, or in a window of its own. It was numbered by itself before, up to 0.6.2, and has the version of pparse from now on.
