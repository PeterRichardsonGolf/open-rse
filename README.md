# Open-RSE

**The open classic tactical shooter engine.** Open-RSE runs *Tom Clancy's Rainbow Six: Rogue Spear* and the
*Black Ops* mod on modern systems, from your own copy of the game. Also planned, is the ability to play other classic Redstorm tiles in the engine. 
It is written in Rust.

It is a fork of **[rogue-reborn by cwvh](https://github.com/cwvh/rogue-reborn)**, who built the original engine our project stands on.
Huge credit to them. The project is now called Open-RSE; the repository still has its old name, `rogue-reborn`.

![a firefight in a hotel hallway, in third person](screenshots/firefight.webp)

## Status

This is early. There are no downloads yet, so you [build it yourself](#build).

**Works today**

- The original missions, alone or with a team the AI plays.
- Team games over a network, with friends or bots, in rounds with a lobby and a results screen.
- The original's levels, characters, animations, weapons and sounds, read from your game's own files.
- Black Ops: its missions, mods and menus.
- Mouse and keyboard, and controllers.

**In the works**

- Smarter AI for your team, modern gun handling and larger teams, each as a setting.
- Not every mission can be finished by the AI alone yet.
- Network play needs more testing between real players over the internet.

**The goal** is to match the original's features and feel, and to fix its old bugs and limits. Changes to how the game
plays are settings, so the original stays the original.

| Platform | State |
| --- | --- |
| Linux, x86-64 | played and tested most |
| Windows, x86-64 | built automatically; needs testers |
| Steam Deck | not tested; the Linux build should run |
| macOS | never built or tested; needs someone with a Mac |

## You need your own copy

No game files are included: no maps, textures, models, sounds, menus or programs. You need an installed copy of Rogue
Spear or Black Ops. Your install is only read.

## Build

You need git, a recent stable [Rust](https://rustup.rs) and CMake.

**Linux** (the packages are for Ubuntu 24.04):

```sh
sudo apt install build-essential cmake pkg-config libxrandr-dev libxinerama-dev libxcursor-dev libxi-dev \
    libwayland-dev wayland-protocols libxkbcommon-dev libgl1-mesa-dev libasound2-dev libudev-dev
git clone REPOSITORY    # the address under this page's green Code button
cd rogue-reborn
cargo build --release
```

**Windows:** install [w64devkit](https://github.com/skeeto/w64devkit) and put its `bin` folder on your `PATH`. Then:

```sh
rustup target add x86_64-pc-windows-gnu
git clone REPOSITORY    # the address under this page's green Code button
cd rogue-reborn
cargo build --release --target x86_64-pc-windows-gnu
```

The programs are in `target/release` on Linux and `target/x86_64-pc-windows-gnu/release` on Windows. Add
`--features pad` for Steam Controller support; it needs SDL3 installed.

## Play

Run these from the repository folder. On Windows, use the path above and `rr.exe`.

```sh
target/release/rr --game-dir "/path/to/Rogue Spear" --level rm11    # the folder is remembered
target/release/rr --list-levels
target/release/rr --level rm11 --difficulty hard
```

`--game-dir` takes the install folder, the one with `data` in it. Without it the game looks in the usual places.

**The original's menus** are read from your own copy of the game's program file. This works best with
Black Ops 2.0; others are tested less. It needs Python 3. Make them once, then start `rr` with no level:

```sh
python3 -I tools/menus_extract.py --exe "/path/to/the game's program file"
target/release/rr
```

| Input | Action |
| --- | --- |
| W A S D, mouse | move, look |
| Left mouse | fire |
| Right mouse (hold) | walk instead of run |
| Left Ctrl | crouch or stand |
| Q / E (hold) | peek left / right |
| Space or Backspace | open or close a door |
| R | reload |
| 1 / 3 | gun / frag grenade: hold left mouse to wind up, let go to throw |
| F | third-person view |
| F2 | save a screenshot and a report of the spot, for bug reports |

All options, keys and settings are in [docs/development.md](docs/development.md).

## Multiplayer

```sh
rr --host --level citystreet_large --name NAME      # host and play
rr --connect HOST:27960 --side blue --name NAME     # join
rrsrv --level citystreet_large --teams --rounds     # a dedicated server
```

Everyone must build from the same commit. `scripts/mp.sh` starts a game against bots on your own machine. See
[docs/multiplayer.md](docs/multiplayer.md) for how it works.

<p><img src="screenshots/lobby.webp" width="49%" alt="the multiplayer lobby"> <img src="screenshots/multiplayer.webp" width="49%" alt="a Team Survival round on citystreet_large"></p>

## Help wanted

- **Testers** on Windows, Steam Deck and Linux.
- **Mac owners**, to build it there and say what breaks.
- **Rogue Spear players** who can say what feels wrong next to the original.
- **Networking people**, for our network play and for how the original's worked.
- **Modders**, to try their mods and say what does not load.
- **Developers and co-maintainers.**

Found a bug? [Open an issue](../../issues). Press F2 where it happens and
attach the two files it saves in `debug/`. Questions, ideas and offers to help go in
[Discussions](../../discussions).

## Credits

[rogue-reborn](https://github.com/cwvh/rogue-reborn) by cwvh is the engine Open-RSE is forked from.

.MAP and .RSB parsing credit to [RSE-file-formats](https://github.com/AlexKimov/RSE-file-formats)
by Alexander Evdokimov. I adapted his 010 templates to Rust in 2023. As of 2026, frontier
LLMs can work out all the critical game formats in minutes.

The modern HUD's stance figures (`assets/hud/`, shapes unchanged, drawn in the text colour):

- Person icon by Delapouite, https://game-icons.net, CC BY 3.0
- Kneeling icon by Delapouite, https://game-icons.net, CC BY 3.0

The launcher's Kenney crosshairs (`assets/crosshairs/kenney-shapes.txt`) are the shapes of the Crosshair Pack by
Kenney, https://kenney.nl, CC0 1.0, generated from the pack's vector shapes by `tools/kenney_shapes.py` and committed.

3D headphone sound hears each 3D sound through a set of measured ear responses, loaded at run time
from `addons/hrtf` and never part of this repository. The set Black Ops uses is the one built into
its sound library (OpenAL Soft's built-in set); `tools/hrtf_extract.py` takes it out of the
player's own copy. That set is made from the KEMAR dummy-head measurements by Bill Gardner and
Keith Martin at the MIT Media Lab (1994), which are free to use with credit to their authors.

## License

The code is under the [0BSD license](LICENSE). See [THIRD_PARTY_NOTICES](THIRD_PARTY_NOTICES) for
the game and the work this builds on.
