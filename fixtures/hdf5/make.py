"""HDF5 fixtures for ppnxt: filters szip, nbit, scaleoffset; external data files; virtual datasets. With the bytes h5py reads."""
import json, os
import numpy as np
import h5py

O = "/w/out"
os.chdir(O)
refs = {}


LATER = []


def ref(file, name, arr=None, stored=False):
    """What h5py reads, from the file opened again (not from its cache of chunks). ``stored``: in the type of the file, unconverted."""
    LATER.append((file, name, stored))


def read_all():
    for file, name, stored in LATER:
        with h5py.File(file, "r") as f:
            d = f[name]
            if stored:
                arr = np.empty(d.shape, dtype=d.dtype)
                d.id.read(h5py.h5s.ALL, h5py.h5s.ALL, arr, mtype=d.id.get_type())
            else:
                arr = d[()]
        key = "%s:%s" % (file, name)
        path = "%s.%s.bin" % (file, name.strip("/").replace("/", "."))
        np.ascontiguousarray(arr).tofile(os.path.join("refs", path))
        refs[key] = {"dtype": arr.dtype.str, "shape": list(arr.shape), "bytes": path}


os.makedirs("refs", exist_ok=True)
rng = np.random.default_rng(7)

# --- filters ---
with h5py.File("filters.h5", "w", libver="earliest") as f:
    i32 = (np.arange(10 * 13, dtype="<i4").reshape(10, 13) * 37 - 900)
    f32 = (rng.standard_normal((9, 11)) * 50).astype("<f4")
    f64 = (rng.standard_normal(70) * 1000).astype("<f8")
    u8 = rng.integers(0, 200, size=(33,), dtype="u1")
    i16 = rng.integers(-3000, 3000, size=(7, 9), dtype="<i2")
    for name, arr, kw in [
        ("szip_nn_i32", i32, dict(compression="szip", compression_opts=("nn", 8))),
        ("szip_ec_f32", f32, dict(compression="szip", compression_opts=("ec", 16))),
        ("szip_shuffle_i32", i32, dict(compression="szip", compression_opts=("nn", 32), shuffle=True, chunks=(8, 13))),
        ("szip_nn_i16", i16, dict(compression="szip", compression_opts=("nn", 8))),
        ("szip_ec_u8", u8, dict(compression="szip", compression_opts=("ec", 8))),
        ("szip_nn_u16_wide", rng.integers(0, 60000, size=(3, 300), dtype="<u2"), dict(compression="szip", compression_opts=("nn", 16), chunks=(2, 300))),
        ("szip_nn_f64", f64, dict(compression="szip", compression_opts=("nn", 8))),
        ("szip_smooth_i16", (np.arange(400, dtype="<i2") // 7).reshape(20, 20), dict(compression="szip", compression_opts=("nn", 32), chunks=(10, 20))),
        ("szip_be_i16", i16.astype(">i2"), dict(compression="szip", compression_opts=("nn", 8))),
        ("scaleoffset_i32", i32, dict(scaleoffset=0)),
        ("scaleoffset_i16", i16, dict(scaleoffset=0)),
        ("scaleoffset_u8", u8, dict(scaleoffset=0)),
        ("scaleoffset_bits_i32", i32, dict(scaleoffset=11)),
        ("scaleoffset_f32", f32, dict(scaleoffset=2)),
        ("scaleoffset_f64", f64, dict(scaleoffset=3)),
        ("scaleoffset_shuffle_i32", i32, dict(scaleoffset=0, shuffle=True)),
        ("scaleoffset_gzip_f32", f32, dict(scaleoffset=1, compression="gzip")),
        ("scaleoffset_const_i32", np.full((5, 6), 42, "<i4"), dict(scaleoffset=0)),
    ]:
        chunks = kw.pop("chunks", None) or tuple(max(1, s // 3 + 1) for s in arr.shape)
        d = f.create_dataset(name, data=arr, chunks=chunks, **kw)
        ref("filters.h5", name, d[()])

    # nbit: integer types with fewer bits than they are wide, and floats as they are.
    def nbit(name, base, precision, offset, arr, shuffle=False, fill=None):
        tid = base.copy()
        tid.set_precision(precision)
        tid.set_offset(offset)
        space = h5py.h5s.create_simple(arr.shape)
        plist = h5py.h5p.create(h5py.h5p.DATASET_CREATE)
        plist.set_chunk(tuple(max(1, s // 2) for s in arr.shape))
        if shuffle:
            plist.set_shuffle()
        plist.set_filter(h5py.h5z.FILTER_NBIT, h5py.h5z.FLAG_OPTIONAL, ())
        dsid = h5py.h5d.create(f.id, name.encode(), tid, space, plist)
        dsid.write(h5py.h5s.ALL, h5py.h5s.ALL, np.ascontiguousarray(arr))
        ref("filters.h5", name, stored=True)

    nbit("nbit_i32", h5py.h5t.STD_I32LE, 12, 0, (np.arange(60, dtype="<i4").reshape(6, 10) * 31 % 2000) - 1000)
    nbit("nbit_u16", h5py.h5t.STD_U16LE, 10, 3, (np.arange(45, dtype="<u2") * 97 % 1024) << 3)
    nbit("nbit_i8", h5py.h5t.STD_I8LE, 5, 1, ((np.arange(40, dtype="<i1") % 32) - 16) * 2)
    nbit("nbit_shuffle_u32", h5py.h5t.STD_U32LE, 20, 4, ((np.arange(50, dtype="<u4") * 7919) % (1 << 20)) << 4, shuffle=True)
    nbit("nbit_f32", h5py.h5t.IEEE_F32LE, 32, 0, (rng.standard_normal((5, 8)) * 9).astype("<f4"))
    nbit("nbit_be_i32", h5py.h5t.STD_I32BE, 14, 0, (np.arange(30, dtype=">i4") * 523 % 16000) - 8000)

# --- external data files ---
one = (np.arange(24, dtype="<f4") / 4).reshape(4, 6)
one.tofile("ext_one.bin")
with h5py.File("external.h5", "w") as f:
    f.create_dataset("one", shape=one.shape, dtype=one.dtype, external=[("ext_one.bin", 0, one.nbytes)])
    many = np.arange(40, dtype="<i4").reshape(5, 8)
    raw = many.tobytes()
    with open("ext_a.bin", "wb") as a:
        a.write(b"\xee" * 16 + raw[:64])
    with open("ext_b.bin", "wb") as b:
        b.write(raw[64:100])
    with open("ext_c.bin", "wb") as c:
        c.write(b"\xdd" * 8 + raw[100:] + b"\xcc" * 12)
    f.create_dataset("many", shape=many.shape, dtype=many.dtype, external=[("ext_a.bin", 16, 64), ("ext_b.bin", 0, 36), ("ext_c.bin", 8, 60)])
    f.create_dataset("missing", shape=(3,), dtype="<i2", external=[("ext_gone.bin", 0, 6)])
    f.create_dataset("inside", data=np.arange(5, dtype="<i8"))
    for n in ("one", "many", "inside"):
        ref("external.h5", n, f[n][()])

# --- virtual datasets ---
with h5py.File("vsrc1.h5", "w") as f:
    f.create_dataset("data", data=np.arange(100, 120, dtype="<i4"))
with h5py.File("vsrc2.h5", "w") as f:
    f.create_dataset("data", data=np.arange(200, 230, dtype="<i4").reshape(3, 10))
with h5py.File("vgone.h5", "w") as f:
    f.create_dataset("data", data=np.arange(5, dtype="<i4"))
with h5py.File("virtual.h5", "w", libver="latest") as f:
    f.create_dataset("local", data=np.arange(10, dtype="<i4") - 50)
    lay = h5py.VirtualLayout(shape=(4, 10), dtype="<i4")
    lay[0, :] = h5py.VirtualSource("vsrc1.h5", "data", shape=(20,))[:10]
    lay[1, 2:8] = h5py.VirtualSource("vsrc1.h5", "data", shape=(20,))[12:18]
    lay[2, ::2] = h5py.VirtualSource("vsrc2.h5", "data", shape=(3, 10))[1, :5]
    lay[3, :] = h5py.VirtualSource(".", "local", shape=(10,))
    f.create_virtual_dataset("mixed", lay, fillvalue=-1)
    lay2 = h5py.VirtualLayout(shape=(2, 5), dtype="<i4")
    lay2[0] = h5py.VirtualSource("vgone.h5", "data", shape=(5,))
    lay2[1] = h5py.VirtualSource(".", "local", shape=(10,))[5:]
    f.create_virtual_dataset("gone", lay2, fillvalue=7)
    ref("virtual.h5", "mixed", f["mixed"][()])
read_all()
LATER.clear()
os.remove("vgone.h5")
ref("virtual.h5", "gone")
read_all()

json.dump(refs, open("refs/refs.json", "w"), indent=1, sort_keys=True)
print(len(refs), "datasets")
