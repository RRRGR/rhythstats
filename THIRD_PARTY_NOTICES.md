# Third-party notices and release review

RhythStats contains third-party material. The license for RhythStats's own
contributions is in `LICENSE`; it does not override third-party terms or grant
rights to game content.

## sdvx_helper

The optional Windows bundle includes the unmodified contents of the
[sdvx_helper v.2.0.7 release archive](https://github.com/dj-kata/sdvx_helper/releases/tag/v.2.0.7).
The helper's Apache License 2.0 and its packaged dependency notices are included
at `sdvx_helper/LICENSE` and `sdvx_helper/frozen_application_license.txt`.
The following embedded assets are present in all RhythStats distributions.

The PNG recognition templates and `data/sdvx/catalog.json` originate from
[sdvx_helper](https://github.com/dj-kata/sdvx_helper), commit
`7aeb142df7caa4716dec51c1f1df26c756bdddae`. Its project license is Apache
License 2.0, included in `data/sdvx/LICENSE`. The catalog was converted from
`resources/musiclistv2.sdvxh`; see `data/sdvx/README.md` for the conversion.
`data/sdvx/master.json` was also generated from that upstream file.

## oraja_helper and Walkure Offline

The native BMS helper implements player events, statistics and browser views from [oraja_helper](https://github.com/dj-kata/oraja_helper/tree/c089297726bfd79241917253bc318a7b18215f6f). The optional Python launcher uses a separately installed copy.

The Rust Walkure calculator and embedded recommendation model use the MIT-licensed [Walkure Offline project](https://github.com/naktazdim/walkure-offline/tree/3836d501cd05da8fd8fd4fdc1881b3115399c55b). The compressed model contains its original `assets/data/recommendation-model-entries.json`. The license and copyright notice are in [data/oraja/WALKURE-LICENSE](data/oraja/WALKURE-LICENSE).

## osu!mania 7K chart estimates

The song selection panel uses [Mania Tracker's dan-calc and Prism](https://github.com/aleju03/mania-tracker/tree/3bbdd675d88b7bac5ab48ed0bc358741d747fe5e/algorithms)
(MIT, copyright 2026 aleju03) and its ports of [osumania_map_analyser](https://github.com/LeoBlackMT/osumania_map_analyser)
(MIT, copyright 2026 Leo_Black). The native leoblack-ett build includes Etterna's
MinaCalc and musl math routines. The release dependency notices include the
shared licenses and the Etterna and musl notices under leoblack-ett.

The musl exponential, logarithm and power routines include the following
MIT notices. The MIT terms are in `leoblack-ett-0.1.0/native/musl/COPYRIGHT`
under `dependency-notices/`.

```text
Copyright (c) 2017-2018, Arm Limited.
Copyright (c) 2018, Arm Limited.
SPDX-License-Identifier: MIT
```

The musl files `erf.c` and `erff.c` carry this notice:

```text
Copyright (C) 1993 by Sun Microsystems, Inc. All rights reserved.

Developed at SunPro, a Sun Microsystems, Inc. business.
Permission to use, copy, modify, and distribute this
software is freely granted, provided that this notice
is preserved.
```

## Online difficulty tables

RhythStats retrieves K-Shoot MANIA ratings directly from the public [OS/US v5 difficulty table](https://docs.google.com/spreadsheets/d/13KWwfk0_gyNdVad-8Bhy7F1r2mYRSykh9vC0qx6fSkM/edit#gid=144278610).
BMS difficulty data is fetched from the table publishers used by the configured
BMS players. Table listings are cached on the user's PC for offline use. The
publishers' terms apply to the retrieved material.


## Rust dependencies

The application uses third-party Rust crates listed in `Cargo.lock`, including
transitive dependencies and platform-specific packages. Their licenses and
copyright notices are separate from the RhythStats license. Release packages
include a target-specific inventory and available license and notice files in
`dependency-notices/`. The inventory includes packages used to build the app
as well as packages whose code may appear in the binary. On macOS, these files
are in `RhythStats.app/Contents/Resources/`. The local `compat/xattr` package
is a RhythStats adapter for the current xattr crate. It contains no upstream
xattr 0.2 source.

- `crc-catalog 2.5.0` supplies the MIT and Apache-2.0 texts under `LICENSES/`.
  Both are included in `dependency-notices/`.
- `simd_helpers 0.1.0` includes the upstream MIT license and Luca Barbato's
  copyright notice. Upstream explicitly applies these terms to the 0.1.0
  release and to the generated code.
  [Upstream license statement](https://github.com/lu-zero/simd_helpers#license)
- `seahash 4.1.0` includes the MIT text with the upstream-code attributions
  recorded by Debian for this version, covering ticki and Tom Almeida.
  [Debian copyright record](https://metadata.ftp-master.debian.org/changelogs/main/r/rust-seahash/rust-seahash_4.1.0-1_copyright)
- `mac 0.1.1` is distributed under the Apache-2.0 option declared by the
  release. The supplement includes the full license and the published
  metadata. The unmodified crate has no upstream NOTICE file.
  [Release manifest](https://github.com/reem/rust-mac/blob/66afc663b68a65633ea165c742b5a9c6734581c2/Cargo.toml)
- `zune-inflate 0.2.54` uses the Apache-2.0 option for the crate's own code.
  The supplement preserves the upstream license notices and the libdeflate
  MIT notice for the libdeflate material credited by the crate. The exact
  libdeflate revision used upstream is unconfirmed.
  [Crate source](https://github.com/etemesi254/zune-image/tree/69502ce83fdfecdd0beefd677e2abb3781b29d98/zune-inflate)
- `convert_case 0.4.0` declares MIT and lists David Purdum as its author.
  The supplement includes the upstream MIT license added two commits after
  the release revision in May 2020, with David Purdum's 2020 copyright
  notice. The current repository uses a separate 2025 notice.
  [0.4.0 manifest](https://github.com/rutrum/convert-case/blob/300d9eef9e8c970e15f324afbc3df8b6a4ebbf71/Cargo.toml)
  [May 2020 license addition](https://github.com/rutrum/convert-case/commit/f72ca63c9d579fbab22e361c76e39d31d1e86a2e)
  [Current upstream LICENSE](https://github.com/rutrum/convert-case/blob/master/LICENSE)

[Zed's lockfile](https://raw.githubusercontent.com/zed-industries/zed/main/Cargo.lock)
records the same `seahash` and `simd_helpers` versions and registry checksums.
[Atlas Manager's supplement manifest](https://github.com/Atlas-OS/Atlas/blob/main/app/licenses/supplements.json)
records the later upstream license additions for `seahash` and
`simd_helpers`, and corroborates the pinned `zune-inflate` notice source.
