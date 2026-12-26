"""Generate the .npy fixtures. Needs numpy; the committed files were made with numpy 2.3.5."""

from pathlib import Path

import numpy as np

ROOT = Path(__file__).resolve().parent.parent


def save(name, array, version=None):
    with open(ROOT / name, "wb") as f:
        np.lib.format.write_array(f, array, version=version)


save("matrix.npy", np.asfortranarray(np.arange(6, dtype=">f4").reshape(2, 3)))
fields = np.dtype([("id", "<u2"), ("λ", [("x", "<f8", (2,)), ("when", "<M8[ns]")])], align=True)
save("records.npy", np.zeros(2, dtype=fields), version=(3, 0))
save("objects.npy", np.array([1, "two", None, {"k": [2.5]}], dtype=object))
