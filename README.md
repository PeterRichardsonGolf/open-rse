# Open-RSE

**The open classic tactical shooter engine.** Open-RSE runs *Tom Clancy's Rainbow Six: Rogue Spear* and the
*Black Ops* mod on modern systems, from your own copy of the game. Also planned is the ability to play other classic
Red Storm titles in the engine. It is written in Rust.

It is a fork of **[rogue-reborn by cwvh](https://github.com/cwvh/rogue-reborn)**, who built the original
engine our project stands on.
Huge credit to them.

![a team beside a tanker truck at sunset](screenshots/m26-team.webp)

<p><img src="screenshots/m16-walkway.webp" width="49%" alt="a team on a covered walkway"> <img src="screenshots/m16-classic-hud.webp" width="49%" alt="a team in an indoor garden, with the original's HUD"></p>
<p><img src="screenshots/m25-rain.webp" width="49%" alt="a team in a street in the rain"> <img src="screenshots/m31-snow.webp" width="49%" alt="a team outside a house in the snow"></p>
<p><img src="screenshots/m30-night-vision.webp" width="49%" alt="night vision at a gate"> <img src="screenshots/planning-map.webp" width="49%" alt="the planning map with the teams' routes"></p>
<p><img src="screenshots/kit-selection.webp" width="49%" alt="the kit selection page"></p>

## Status

This is early: expect bugs. [Download](#download) a test release, or [build it yourself](#build).

**Works today**

- The original's missions, campaign and Terrorist Hunt, alone or with teams the AI plays.
- Planning: the planning maps, waypoints, go codes, rules of engagement, and the game's own plans.
- Watch mode: the AI plays the whole plan and you look on, or take over any man.
- A launcher: pick a mission, your men, their gear and uniforms, a plan and your settings, then play.
- Planning in the launcher: draw and change your teams' routes and orders on a floor plan or a 3D view of the building, look
  from any point as your man would see it, and save the plan for the game.
- Two kinds of AI teammates: the original's, or Elite, ours, whose teams search room by room, share what they see, take
  cover and stop to fight a terrorist far away.
- Terrorist Hunt with the number of terrorists you choose, up to teams of six on your side.
- Terrorists that patrol and hold posts in teams, talk, smoke and rest, give up, and guard their hostages.
- Your team's orders, door charges, mines, sensors, night vision and mission vehicles.
- The original's HUD, or a modern one.
- The original's levels, characters, animations, weapons and sounds, read from your game's own files.
- Black Ops: its missions, mods and menus.
- Rogue Spear on its own: its missions and its own menus.
- Team games over a network, with friends or bots, in rounds with a lobby and a results screen.
- Terrorist Hunts together over a local network, set up in the launcher.
- Mouse and keyboard, and controllers.

**In the works**

- The AI alone finishes most of the campaign with the game's own plans, but not every mission yet.
- Split screen: Terrorist Hunts for up to four players on one screen, a controller each. It is new and still being tested.
- The Elite squad AI and modern gun handling, both settings, are still being tuned.
- More planning tools in the launcher: waiting for another team, and sharing plans.
- Some of the original's options, and objects on the maps that should break.
- Maps of other classic Red Storm games. Their files can be read, but the maps are not playable yet.
- Network play needs more testing between real players over the internet.

**The goal** is to match the original's features and feel, and to fix its old bugs and limits. Changes to how the game
plays are settings, so the original stays the original.

| Platform | State |
| --- | --- |
| Linux, x86-64 | played and tested most |
| Windows, x86-64 | played on one PC (Windows 11, NVIDIA); needs testers |
| Steam Deck | not tested; the Linux build should run |
| macOS | never built or tested; needs someone with a Mac |

## You need your own copy

No game files are included: no maps, textures, models, sounds, menus or programs. You need an installed copy of Rogue
Spear or Black Ops. Your install is only read.

## Download

Get the newest version from [Releases](../../releases):

| System | File |
| --- | --- |
| Windows | `windows-x64.zip` |
| Linux | `linux-x64.tar.gz` (Ubuntu 22.04 or a system as new) |
| Arch Linux | `x86_64.pkg.tar.zst`, installed with `sudo pacman -U` |

1. Unpack the archive into a folder of its own, not into the game's folder.
2. Start `open-rse` (`open-rse.exe` on Windows).
3. It looks for your game where it is usually installed. If it finds none, go to OPTIONS, LIBRARY and type the path of the
   game's folder, the one with `data` in it.

The first start reads the game's menus from your own copy, so it takes a little longer. Settings and saves stay in the
`userdata` folder beside the program; to update, unpack the new version over the old one. The Arch package keeps them in
your user folders. The programs are not signed, so Windows may warn you: compare your download with `SHA256SUMS`.

## Build

You need git, a recent stable [Rust](https://rustup.rs) and CMake.

**Linux** (the packages are for Ubuntu 24.04):

```sh
sudo apt install build-essential cmake pkg-config libxrandr-dev libxinerama-dev libxcursor-dev libxi-dev \
    libwayland-dev wayland-protocols libxkbcommon-dev libgl1-mesa-dev libasound2-dev libudev-dev
git clone REPOSITORY    # the address under this page's green Code button
cd open-rse
cargo build --release --features launcher
```

**Windows:** install [w64devkit](https://github.com/skeeto/w64devkit) and put its `bin` folder on your `PATH`. Then:

```sh
rustup target add x86_64-pc-windows-gnu
git clone REPOSITORY    # the address under this page's green Code button
cd open-rse
cargo build --release --features launcher --target x86_64-pc-windows-gnu
```

The programs are in `target/release` on Linux and `target/x86_64-pc-windows-gnu/release` on Windows. For
Steam Controller support build with `--features launcher,pad`; it needs SDL3 installed.

## Play

Run these from the repository folder. On Windows, use the path above and add `.exe` to the names.

**The launcher** is the easy way in:

```sh
target/release/rrlaunch --game-dir "/path/to/Rogue Spear"
```

**Or start a level directly:**

```sh
target/release/rr --game-dir "/path/to/Rogue Spear" --level rm11    # the folder is remembered
target/release/rr --list-levels
target/release/rr --level rm11 --difficulty hard
```

`--game-dir` takes the install folder, the one with `data` in it. Without it the game looks in the usual places.

**The original's menus** are read from your own copy of the game's program file. A Rogue Spear install gets Rogue
Spear's, a Black Ops install Black Ops's, and a folder with both gets Black Ops's. Black Ops 2.0 is tested most;
other versions may be refused, and the game then says so. The game and the launcher make the menus by themselves at
a start when the folder has none, so just start `rr` with no level. Rogue Spear's menus have no mods page: pick
mods in the launcher.

```sh
target/release/rr
```

| Input | Action |
| --- | --- |
| W A S D, mouse | move, look |
| Left mouse | fire |
| Right mouse (hold) | walk instead of run |
| C | crouch or stand |
| Q / E (hold) | peek left / right |
| Space or Backspace | open or close a door |
| R / B | reload / change the rate of fire |
| 1 or 2 | take out the gun, or change to the other one |
| 3 | grenade: hold left mouse to wind up, let go to throw |
| 4 / 5 | gadget / night vision |
| Page Up / Page Down | change team |
| F | hold the team, or let it go on |
| J K L M | go codes A, B, C, D |
| T | the map on the whole screen |
| F1 | first or third-person view |
| / | watch the AI play |
| F2 | save a screenshot and a report of the spot, for bug reports |

All options, keys and settings are in [docs/development.md](docs/development.md).

## Multiplayer

```sh
rr --host --level citystreet_large --name NAME      # host and play
rr --connect HOST:27960 --side blue --name NAME     # join
rrsrv --level citystreet_large --teams --rounds     # a dedicated server
```

Everyone needs the same version. `scripts/mp.sh` starts a game against bots on your own machine. See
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
