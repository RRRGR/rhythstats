The PNG templates and music catalog originate from [sdvx_helper](https://github.com/dj-kata/sdvx_helper), commit `7aeb142df7caa4716dec51c1f1df26c756bdddae`, distributed under the Apache License 2.0 (see LICENSE).

`catalog.json` and `master.json` were generated from `resources/musiclistv2.sdvxh` with `convert_catalog.py`. The converter rejects pickle globals and extracts only the title, artist, difficulty, level, and jacket hash fields.
