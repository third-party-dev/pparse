import json
import struct

with open("tiny.safetensors", "rb") as f:
    length = struct.unpack("<Q", f.read(8))[0]
    header = json.loads(f.read(length))
    tensor = header["w"]
    begin, end = tensor["data_offsets"]
    f.seek(8 + length + begin)
    values = struct.unpack("<4f", f.read(end - begin))

print(tensor["shape"], values)
