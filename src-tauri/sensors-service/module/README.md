# Vendored PawnIO modules

`AMDFamily17.bin` (AMD families 17h-1Ah) and `IntelMSR.bin` (Intel, experimental) are official,
signed modules from [PawnIO.Modules](https://github.com/namazso/PawnIO.Modules), copied unmodified
from the release asset and embedded in `sidedeck-sensors.exe`. Only the one for the CPU's vendor is
loaded.

- Release: `0.2.12` (tag `34be4e1f320b8ae69be6f3172bb62f2ace3f36d3`, commit
  `40a95f0c812b09f78e05b2d5aa4614cbcef67b0a`)
- Asset: <https://github.com/namazso/PawnIO.Modules/releases/download/0.2.12/release_0_2_12.zip>
  (SHA-256 `09698897ce19b92f1043a2e322cfcf0b1fe823e0b576971b178a65244fb0af9d`)
- `AMDFamily17.bin` SHA-256: `dae74615761b78bdf064dfb3e136252ddcc6fc727d88f14738d0e5800d427a91`
- `IntelMSR.bin` SHA-256: `30a5a302283de1e080dfee99e686eca91d7e53e911095cb91a320fb961f1ce12`
  (both checked by a test)
- Source: `AMDFamily17.p` and `IntelMSR.p` from the same tag, kept here unmodified. Building them
  needs the Pawn compiler and the include files of that repository.
- Licence: LGPL-2.1-or-later, text in `COPYING`. LGPL-2.1 section 3 allows distributing under the
  GPL version 2 or any later version, so it is compatible with SideDeck's GPL-3.0-only. They are also
  separate programs that only the PawnIO driver executes.

SideDeck only calls read functions: `ioctl_read_smn` and `ioctl_read_msr` of `AMDFamily17`, and
`ioctl_read_msr` of `IntelMSR` (MSRs `0x1A2`, `0x1B1`, `0x606` and `0x611`). `IntelMSR` also has
`ioctl_write_msr`, which is never called. No other module is shipped or loaded.
