from pathlib import Path
from fixtures_tflite import FB, buffer_table, string, table, tables, tiny_tflite, u32
root = Path(__file__).resolve().parent.parent
(root / 'tiny.tflite').write_bytes(tiny_tflite(external=False, appended_zip=False))
metadata = FB().build({0: string('pparse fixture')}, identifier=b'M001')
model = FB().build({0: u32(3), 3: string('metadata fixture'), 4: tables([buffer_table(), buffer_table(metadata)]), 6: tables([table({0: string('TFLITE_METADATA'), 1: u32(1)})])})
(root / 'metadata.tflite').write_bytes(model)
(root / 'external.tflite').write_bytes(tiny_tflite(external=True, appended_zip=False))
