# Vendored PawnIO module

`AMDFamily17.bin` is the official, signed AMD family 17h-1Ah module from
[PawnIO.Modules](https://github.com/namazso/PawnIO.Modules), copied unmodified from the release
asset and embedded in `sidedeck-sensors.exe`.

- Release: `0.2.12` (tag commit `34be4e1f320b8ae69be6f3172bb62f2ace3f36d3`)
- Asset: <https://github.com/namazso/PawnIO.Modules/releases/download/0.2.12/release_0_2_12.zip>
  (SHA-256 `09698897ce19b92f1043a2e322cfcf0b1fe823e0b576971b178a65244fb0af9d`)
- `AMDFamily17.bin` SHA-256: `dae74615761b78bdf064dfb3e136252ddcc6fc727d88f14738d0e5800d427a91`
  (checked by a test)
- Source: `AMDFamily17.p` from the same tag, kept here unmodified. Building it needs the Pawn
  compiler and the include files of that repository.
- Licence: LGPL-2.1-or-later, text in `COPYING`. LGPL-2.1 section 3 allows distributing under the
  GPL version 2 or any later version, so it is compatible with SideDeck's GPL-3.0-only. It is also a
  separate program that only the PawnIO driver executes.

SideDeck only calls its two read functions, `ioctl_read_smn` and `ioctl_read_msr`. No other module
is shipped or loaded.
