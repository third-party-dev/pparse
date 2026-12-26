"""Writes tflite.bfbs.expect from flatc's JSON reflection output (tflite.bfbs.json): the lines the
Rust test compares with what the reader finds. Run: python3 gen_expect.py  (in this directory)."""
import json
j = json.load(open("tflite.bfbs.json"))
out = []
def ty(t):
    return "%s/%s/%d/%d/%d/%d" % (t.get("base_type", "None"), t.get("element", "None"), t.get("index", -1), t.get("fixed_length", 0), t.get("base_size", 4), t.get("element_size", 0))
for o in j["objects"]:
    out.append("object %s struct=%d minalign=%d bytesize=%d fields=%d" % (o["name"], o.get("is_struct", False), o.get("minalign", 0), o.get("bytesize", 0), len(o["fields"])))
    for f in o["fields"]:
        out.append("  field %s id=%d off=%d type=%s di=%d dr=%r dep=%d req=%d key=%d opt=%d pad=%d" % (
            f["name"], f.get("id", 0), f.get("offset", 0), ty(f["type"]), f.get("default_integer", 0), float(f.get("default_real", 0.0)),
            f.get("deprecated", False), f.get("required", False), f.get("key", False), f.get("optional", False), f.get("padding", 0)))
for e in j["enums"]:
    out.append("enum %s union=%d under=%s values=%d" % (e["name"], e.get("is_union", False), ty(e["underlying_type"]), len(e["values"])))
    for v in e["values"]:
        out.append("  val %s=%d" % (v["name"], v.get("value", 0)))
out.append("root %s" % j.get("root_table", {}).get("name", ""))
out.append("ident %s ext %s" % (j.get("file_ident", ""), j.get("file_ext", "")))
open("tflite.bfbs.expect", "w").write("\n".join(out) + "\n")
print(len(out))
