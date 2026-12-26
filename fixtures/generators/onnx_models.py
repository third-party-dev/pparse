"""Generate the ONNX fixtures, and what the onnx package reads in them (``plain.onnx.json``). Needs onnx; the
committed files were made with onnx 1.24.0."""

import json
from pathlib import Path

import numpy as np
import onnx
from onnx import TensorProto as T, helper as h, numpy_helper

ROOT = Path(__file__).resolve().parent.parent


def plain(m):
    """A message as a dict of the fields it has; bytes as ``{"hex": ...}``."""

    def one(field, v):
        if field.type == field.TYPE_MESSAGE:
            return plain(v)
        return {"hex": v.hex()} if field.type == field.TYPE_BYTES else v

    out = {}
    for field, v in m.ListFields():
        repeated = field.is_repeated if hasattr(field, "is_repeated") else field.label == field.LABEL_REPEATED
        out[field.name] = [one(field, x) for x in v] if repeated else one(field, v)
    return out


def external(tensor, location, **where):
    tensor.ClearField("raw_data")
    tensor.data_location = T.EXTERNAL
    for k, v in dict(location=location, **where).items():
        tensor.external_data.add(key=k, value=str(v))
    return tensor


def model(graph, **more):
    return h.make_model(graph, producer_name="pparse", ir_version=10, opset_imports=[h.make_opsetid("", 22)], **more)


def main():
    raw = lambda name, a: numpy_helper.from_array(np.asarray(a), name)
    x, y = (h.make_tensor_value_info(n, T.FLOAT, ["batch", 3]) for n in "xy")
    branch = lambda name, v: h.make_graph([h.make_node("Constant", [], [name], value_float=v)], name, [], [h.make_tensor_value_info(name, T.FLOAT, [])])
    nodes = [
        h.make_node("MatMul", ["x", "w/0"], ["h"], name="mul", doc_string="über"),
        h.make_node("If", ["c"], ["b"], name="if", then_branch=branch("t", 1.5), else_branch=branch("e", -0.0)),
        h.make_node("Custom", ["h", "", "b"], ["y"], domain="my.ops", ints=[1, -2, 3], floats=[0.5, 1e30], strings=[b"a", b"\xff"], s="text", i=-7, t=raw("c", np.int8([1, -1]))),
    ]
    weights = [
        raw("w/0", np.arange(9, dtype="<f4").reshape(3, 3)),
        h.make_tensor("shape", T.INT64, [2], [-1, 3]),
        h.make_tensor("typed", T.FLOAT, [2, 2], [1, 2, 3, 4]),
        h.make_tensor("doubles", T.DOUBLE, [1], [0.1]),
        h.make_tensor("words", T.STRING, [2], [b"one", b"\xfe"]),
        h.make_tensor("four", T.INT4, [3], [1, -2, 7]),
        h.make_tensor("scalar", T.BOOL, [], [True]),
        raw("none", np.zeros((0, 4), "<f2")),
        raw("graph", np.arange(2048, dtype="<u2")),
    ]
    graph = h.make_graph(nodes, "main", [x], [y], weights)
    graph.sparse_initializer.append(h.make_sparse_tensor(raw("sparse", np.float32([5, 6])), raw("", np.int64([1, 7])), [3, 4]))
    m = model(graph, functions=[h.make_function("my.ops", "Custom", ["a", "b"], ["r"], [h.make_node("Add", ["a", "b"], ["r"])], [h.make_opsetid("", 22)])])
    h.set_model_props(m, {"k": "v", "long": "x" * 5000})
    data = m.SerializeToString(deterministic=True)
    (ROOT / "plain.onnx").write_bytes(data)
    (ROOT / "plain.onnx.json").write_text(json.dumps(plain(onnx.load_from_string(data)), indent=1, ensure_ascii=False) + "\n")

    a, b = np.arange(6, dtype="<f4"), np.arange(4, dtype="<i8")
    blob = a.tobytes().ljust(64, b"\0") + b.tobytes()
    (ROOT / "external.onnx.data").write_bytes(blob)
    weights = [
        external(raw("a", a.reshape(2, 3)), "external.onnx.data", offset=0, length=24),
        external(raw("b", b), "external.onnx.data", offset=64),
        external(raw("far", b), "external.onnx.data", offset=80, length=32),
        external(raw("up", b), "../external.onnx.data", offset=0, length=32),
        external(raw("gone", b), "none.data", offset=0, length=32),
        raw("inline", np.uint8([1, 2])),
    ]
    (ROOT / "external.onnx").write_bytes(model(h.make_graph([], "g", [], [], weights)).SerializeToString(deterministic=True))


if __name__ == "__main__":
    main()
