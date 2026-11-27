# Third-party notices and release review

RhythStats contains third-party material. The license for RhythStats's own
contributions is in `LICENSE`; it does not override third-party terms or grant
rights to game content.

## sdvx_helper

The optional Windows bundle includes the unmodified contents of the
[sdvx_helper v.2.0.7 release archive](https://github.com/dj-kata/sdvx_helper/releases/tag/v.2.0.7).
The helper's Apache License 2.0 and its packaged dependency notices are included
at `sdvx_helper/LICENSE` and `sdvx_helper/frozen_application_license.txt`.
The following embedded assets are present in both RhythStats distributions.

The PNG recognition templates and `data/sdvx/catalog.json` originate from
[sdvx_helper](https://github.com/dj-kata/sdvx_helper), commit
`7aeb142df7caa4716dec51c1f1df26c756bdddae`. Its project license is Apache
License 2.0, included in `data/sdvx/LICENSE`. The catalog was converted from
`resources/musiclistv2.sdvxh`; see `data/sdvx/README.md` for the conversion.
`data/sdvx/master.json` was also generated from that upstream file.

## Online difficulty tables

RhythStats retrieves K-Shoot MANIA ratings directly from the public [OS/US v5 difficulty table](https://docs.google.com/spreadsheets/d/13KWwfk0_gyNdVad-8Bhy7F1r2mYRSykh9vC0qx6fSkM/edit#gid=144278610).
BMS difficulty data is fetched from the table publishers used by the configured
BMS players. Table listings are cached on the user's PC for offline use. The
publishers' terms apply to the retrieved material.


## Rust dependencies

The application uses third-party Rust crates listed in `Cargo.lock`, including
transitive dependencies and platform-specific packages. Their licenses and
copyright notices are separate from the RhythStats license. Release packages
include a Windows-targeted inventory and available license and notice files in
`dependency-notices/`. The inventory includes packages used to build the app
as well as packages whose code may appear in the binary.

- `crc-catalog 2.5.0` supplies the MIT and Apache-2.0 texts under `LICENSES/`.
  Both are included in `dependency-notices/`.
- `convert_case 0.4.0`, `simd_helpers 0.1.0`, `mac 0.1.1`, and `seahash 4.1.0`
  declare permissive licenses. The reviewed revisions did not supply a license
  text and copyright notice. The supplements preserve their declarations,
  source revisions and SPDX reference texts. The specific copyright notices
  still need confirmation.
- `zune-inflate 0.2.54` includes upstream Zlib and MIT/Apache-2.0 notices in its
  supplement. The supplement also contains the original libdeflate MIT notice
  for the matching CRC tables. Verify the terms applicable to the included code.
