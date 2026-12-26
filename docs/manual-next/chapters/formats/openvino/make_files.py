#!/usr/bin/env python3
"""Make the files of the OpenVINO chapter. Usage: make_files.py DIRECTORY (standard library only)

A small network in OpenVINO's IR version 11, in the layout that openvino.save_model writes: y = x * w + b."""
import struct
import sys
from pathlib import Path

XML = """<?xml version="1.0"?>
<net name="toy" version="11">
  <layers>
    <layer id="0" name="x" type="Parameter" version="opset1">
      <data shape="1,2" element_type="f32" />
      <output><port id="0" precision="FP32"><dim>1</dim><dim>2</dim></port></output>
    </layer>
    <layer id="1" name="w" type="Const" version="opset1">
      <data element_type="f32" shape="1,2" offset="0" size="8" />
      <output><port id="0" precision="FP32"><dim>1</dim><dim>2</dim></port></output>
    </layer>
    <layer id="2" name="times" type="Multiply" version="opset1">
      <input><port id="0"/><port id="1"/></input>
      <output><port id="2" precision="FP32"><dim>1</dim><dim>2</dim></port></output>
    </layer>
    <layer id="3" name="b" type="Const" version="opset1">
      <data element_type="f32" shape="1" offset="8" size="4" />
      <output><port id="0" precision="FP32"><dim>1</dim></port></output>
    </layer>
    <layer id="4" name="plus" type="Add" version="opset1">
      <input><port id="0"/><port id="1"/></input>
      <output><port id="2" precision="FP32"><dim>1</dim><dim>2</dim></port></output>
    </layer>
    <layer id="5" name="y" type="Result" version="opset1">
      <input><port id="0"/></input>
    </layer>
  </layers>
  <edges>
    <edge from-layer="0" from-port="0" to-layer="2" to-port="0" />
    <edge from-layer="1" from-port="0" to-layer="2" to-port="1" />
    <edge from-layer="2" from-port="2" to-layer="4" to-port="0" />
    <edge from-layer="3" from-port="0" to-layer="4" to-port="1" />
    <edge from-layer="4" from-port="2" to-layer="5" to-port="0" />
  </edges>
</net>
"""

if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    folder = Path(sys.argv[1])
    (folder / "toy.xml").write_text(XML)
    (folder / "toy.bin").write_bytes(struct.pack("<3f", 2.0, 0.5, 1.0))
