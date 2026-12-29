<div align="center">

<img src="docs/icon.svg" width="88" alt="">

# Termkyn

**A simple, complete terminal for Linux, in a single file.**

Wayland and X11 · x86_64 and ARM · Free software (MIT)

[**Download**](https://github.com/Axiokyn/Termkyn/releases/latest) &nbsp;·&nbsp; [What it has](#what-it-has) &nbsp;·&nbsp; [Building](#building) &nbsp;·&nbsp; [axiokyn.com](https://axiokyn.com)

<br>

<img src="docs/screenshots/window.webp" alt="Termkyn: the welcome with the computer's details, the prompt, and a download with its bar animated in the text" width="900">

</div>

An app by [Axiokyn](https://axiokyn.com). It is **a single file** that uses no system library: it
runs the same on any distribution, old or new, on Wayland or X11, on 64-bit PCs (x86_64) and ARM
(aarch64).

| Measured on KDE Plasma 6 (Ryzen 5 5600) | |
|---|---|
| Memory of one window | 11 to 18 MB |
| CPU when idle | 0% |
| Showing 128 MB of text | 1.6 seconds |
| Size of the AppImage | 6 MB |

## Installing

Download the AppImage from [Releases](https://github.com/Axiokyn/Termkyn/releases/latest), make it
executable and open it. To have it in the application menu: **Settings, About, Install**, or from
another terminal:

```
chmod +x Termkyn-*.AppImage
./Termkyn-*.AppImage --install
```

It is copied to your own folder and touches nothing in the system. `termkyn --uninstall` deletes
what installing created and keeps the configuration. It comes dark, with a solid background.

There is also a Flatpak, on the same page:

```
flatpak install --user Termkyn-*.flatpak
```

It works the same: a terminal has to reach your shell, your programs and your files, so it opens
outside the sandbox.

## What it has

<p align="center">
  <img src="docs/screenshots/panes.webp" alt="Three panes: a suggestion while typing, a download and some tests" width="49%">
  <img src="docs/screenshots/settings.webp" alt="The settings, where each option has its own drawing" width="49%">
</p>

- **A welcome with your computer's details**: system, processor, graphics, memory and disk, with the
  logo of your distribution and gauges. Five styles, or none. It is built in, there is no need to
  install fastfetch, and it scrolls away with the text like any other output.
- **A good-looking prompt with nothing to configure** (bash, zsh and fish): who you are, the folder
  and the git branch, in nine styles and twelve sets of colors, or with the color you pick for each
  part. If you already use Starship, Powerlevel10k or something similar, yours stays.
- **Progress, animated in the text itself**: when updating the system, installing, downloading,
  copying or compiling, the bar the program draws comes to life right where it is, with fourteen
  animations to choose from; if it only writes a percentage, the letters fill up. Copying gives the
  usual text. If you prefer, it can also be a card with the speed and the time left. The progress
  shows on the tab too.
- **Suggestions while you type** (bash and zsh; fish already has its own): after the cursor, dimmer,
  how the command could go on, from your history, programs and files. Tab or → accepts it, Ctrl + →
  takes one word at a time. With nothing suggested, Tab completes as always.
- **Commands in color as you type them** (bash and zsh; fish already does it): green if the program
  exists and red if it does not, with the options, the quotes and the comments apart. When one fails
  because of a typo, the corrected one is suggested.
- **Passwords covered your way**: when a program asks for one, each letter is covered with a shape
  (dots, stars, hearts, kittens and fourteen more, with four ways of coloring them). Or with a line
  that beats and does not show how many there are. Nothing you type is kept.
- **The cursor you like**: seven shapes, with the thickness you choose, blinking or not. It comes as
  the plain block of any terminal.
- **Commands it recognizes** (bash, zsh and fish, with nothing to configure): a green or red mark
  beside each one, with the error and how long it took. With the mouse over a command, buttons show
  up to copy its output or repeat it.
- **Notifications**: when a long command ends while you are in another window. Clicking one takes you
  back to it.
- **Care in plain sight**: the bar turns red as administrator and orange on another computer.
- **Tabs and panes**: drag them, split them to the right or below, zoom them, and type in all of them
  at once. Each pane keeps its own text size (Ctrl + wheel). On start it can reopen the ones from last
  time, and the window opens with the size it was left with.
- **Drop-down**: a terminal that comes down from an edge with one key and hides by itself.
- **An action finder** (Ctrl + Shift + P): typing two letters is enough to find anything, including
  the commands you already used.
- **Links and files**: with Ctrl and a click, or with the keyboard (Ctrl + Shift + L).
- **Safe pasting**: if it is several lines, it first shows what is about to be pasted.
- **Copying with Ctrl+C**: with text selected, it copies; otherwise, it stops the program as always.
- **Your colors**: those of the window and those of the text are chosen separately, from a ready set
  or one by one. Bold text, like the new versions in an update, has its own color.
- **Images in the text** (Kitty, iTerm2 and Sixel protocols), Nerd Fonts icons, ligatures, color
  emoji, every kind of underline and the full keyboard for editors.
- **Settings you can see**: each option says in one sentence what it does and has its own drawing,
  which shows it working when you hover over it. Changes apply instantly in every window.
- **In your language**: English, Spanish, Brazilian Portuguese, French, German and Italian. It takes
  the one of the system, and you can choose another.

## From another terminal

```
termkyn [options] [folder or program]

-e, --run …     Runs that program instead of the shell. Goes last.
--folder=…      Starts in that folder.
--dropdown      Shows or hides the drop-down (for a keyboard shortcut).
--settings      Opens the settings.
--install       Copies it to your folder and adds it to the application menu.
--uninstall     Deletes what installing created (the configuration stays).
--version       Shows the version.
```

The configuration is in `~/.config/termkyn/config.toml`.

## Security

- No program inside can read what you copied, or type on the command line by itself.
- A link does not run programs: if it leads to one, the folder it is in opens instead.
- What you paste cannot carry hidden keys.
- A text cannot fill the memory with images, or make Termkyn open the system's special files.
- It does not use the network.

## Building

It takes Rust 1.95, `curl` and a linker (`cc`, from GCC or Clang). No C code is compiled and no `-dev`
packages are needed.

```
scripts/build.sh              # the executable for a PC (x86_64)
scripts/build.sh aarch64      # for ARM
scripts/package.sh            # both AppImages, in dist/
scripts/flatpak.sh            # both Flatpaks, in dist/ (it takes flatpak)
scripts/licenses.sh           # rebuilds THIRD-PARTY-LICENSES.md
cargo test --workspace        # the tests
```

How it is split: `termkyn-vt` understands what programs send and keeps the text, `termkyn-core` draws
and decides (without windows, which is why it can all be tested without a screen), `termkyn` talks to
Wayland, X11 and the system, and `packager` builds the packages.

## License

MIT. The fonts and libraries it carries are in [THIRD-PARTY-LICENSES.md](THIRD-PARTY-LICENSES.md).
