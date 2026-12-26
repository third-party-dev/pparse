import json
import struct
import sys
length = 200_000_000_000
header = json.dumps({'large': {'dtype': 'U8', 'shape': [length], 'data_offsets': [0, length]}}, separators=(',', ':')).encode()
header += b' ' * (-len(header) % 8)
with open(sys.argv[1], 'wb') as output:
    output.write(struct.pack('<Q', len(header)) + header)
    output.truncate(8 + len(header) + length)
