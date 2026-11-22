"""Convert upstream musiclistv2.sdvxh without permitting pickle globals."""
import bz2
import io
import json
import pickle
import sys

class RestrictedUnpickler(pickle.Unpickler):
    def find_class(self, module, name):
        raise pickle.UnpicklingError("globals are forbidden")

with bz2.open(sys.argv[1], "rb") as source:
    data = RestrictedUnpickler(source).load()
rows = []
for diff, songs in data["jacket"].items():
    for title, hash_value in songs.items():
        info = data["titles"].get(title)
        if info and diff in ("nov", "adv", "exh", "APPEND") and isinstance(hash_value, str):
            index = {"nov": 3, "adv": 4, "exh": 5, "APPEND": 6}[diff]
            rows.append([title, info[1], diff, info[index], hash_value])
with open(sys.argv[2], "w", encoding="utf-8") as target:
    json.dump(rows, target, ensure_ascii=False, separators=(",", ":"))
if len(sys.argv) > 3:
    with open(sys.argv[3], "w", encoding="utf-8") as target:
        json.dump({title: info[3:7] for title, info in data["titles"].items()}, target, ensure_ascii=False, separators=(",", ":"))
