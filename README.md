# VI Interiors for PengVIn (port)

A port of VI Interiors for Windows 0.7.1-win.20 by CrumbleCode, which continues VI Interiors by PhialsBasement. All buildings, recipes and people are theirs; the PengVIn port is by SilentProvider244.

229 more buildings can be entered, with people in them: homes, sixteen villas and mansions, shops, a hotel, a motel, a church, a gym, a pawn shop, a pizza place and more. No loading screens. Most homes are locked; how many is a setting.

## First start

1. Switch the mod on, start the game and load your save. The mod makes the buildings from the files of your own game, once. If it tells you to drive a few blocks away, do so: the game is still using the last files where you are.
2. When it says that it is done, close the game and start it again. The buildings are open, and their doors are on the map.

## Good to know

- A mod that replaces the outside of a building keeps that one building from being made. With Real Florida these are two of the 229. They are left out, and the log names them. To try them again, delete the folder `left-out` in the mod's data folder.
- The mod holds no files of the game and changes none. What it makes is in its data folder, about 560 MB.
- If the game no longer starts after playing with pengvin.1 or pengvin.2 of this port, delete the file `~/.cache/PengVIn/last-load` once. Only the next load takes a little longer.
- The settings are in Pause > Settings > PengVIn > Mods. Messages are in English, or in German when the game is.
- Home Invasions, a mod of its own, lets you break into the locked homes.

## Source

https://github.com/SilentProvider244/vi-interiors-pengvin. `loader/` is the authors' code unchanged, `layer/` is their Windows layer moved to PengVIn in December 2026. Build with `./build.sh`.

License: GPL-3.0-or-later, see `LICENSE`. Not affiliated with or endorsed by Rockstar Games or Take-Two Interactive.
