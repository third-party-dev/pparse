"""XML, and protobuf as text without a schema: python3 generators/messages.py [NAME...]"""

import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "..")


# Every form of the text format, without a schema.
CONFIG = r"""# A text that no schema is known for.
model_config_list {
  config: <
    name: "resnet" '\x2d50'   # two parts
      "\u2615"
    base_path: '/models/resnet', model_platform: "tensorflow";
    versions: [1, 0x2A, 017, - 3]
    weights [ { key: "a" value: .5 }, < key: "b" value: -1.5e-3f > ]
    raw: "\377\000\t\"" none: [] nothing {}
    limits { low: -inf high: 1e40 big: 18446744073709551615 enabled: true mode: FAST }
  >
  [type.googleapis.com / serving # a comment in a name
    .Extra] { flag: false }
  [serving.ext]: ON
}"""

# Every kind of node, and references.
XML = """<?xml version="1.0" encoding="UTF-8" standalone='yes'?>
<!-- before --><?style type="x"?>
<root xmlns:n="urn:n" a="1 > 0" b='"'>
  <n:item id="1">text<b/> more </n:item><empty/>
  <space> </space>
  <!-- inside --><![CDATA[<raw> & ]] ]]>
  <?target?>
</root>
<!-- after -->"""


def xml():
    yield "every.xml", XML.encode()


def config():
    yield "config.pbtxt", CONFIG.encode()


ALL = {"xml": xml, "config": config}


def main():
    for name in sys.argv[1:] or ALL:
        for path, data in ALL[name]():
            path = os.path.join(OUT, path)
            os.makedirs(os.path.dirname(path), exist_ok=True)
            with open(path, "wb") as f:
                f.write(data)


if __name__ == "__main__":
    main()
