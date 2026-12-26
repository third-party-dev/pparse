#!/usr/bin/env python3
"""Make the files of the NumPy chapter. Usage: make_files.py DIRECTORY (needs numpy)"""
import sys
from pathlib import Path

import numpy as np

if len(sys.argv) != 2:
    sys.exit(__doc__)
folder = Path(sys.argv[1])
grid = np.array([[1, 2, 3], [4, 5, 6]], dtype="<f4")
np.save(folder / "rows.npy", grid)
np.save(folder / "columns.npy", np.asfortranarray(grid))
