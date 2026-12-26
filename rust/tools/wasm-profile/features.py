"""Print a module's imports and the target_features custom section (standard library)."""
import sys


def leb(data, position):
    result = shift = 0
    while True:
        byte = data[position]
        position += 1
        result |= (byte & 0x7F) << shift
        shift += 7
        if byte < 0x80:
            return result, position


def name(data, position):
    length, position = leb(data, position)
    return data[position:position + length].decode(), position + length


for path in sys.argv[1:]:
    data = open(path, "rb").read()
    assert data[:8] == b"\0asm\1\0\0\0", path
    position, features, imports = 8, None, 0
    while position < len(data):
        section = data[position]
        size, position = leb(data, position + 1)
        end = position + size
        if section == 0:
            title, inner = name(data, position)
            if title == "target_features":
                count, inner = leb(data, inner)
                features = []
                for _ in range(count):
                    prefix = chr(data[inner])
                    feature, inner = name(data, inner + 1)
                    features.append(prefix + feature)
        elif section == 2:
            imports, _ = leb(data, position)
        position = end
    print(f"{path}: {len(data)} bytes, {imports} import(s), target_features: "
          f"{' '.join(features) if features is not None else '(section absent)'}")
