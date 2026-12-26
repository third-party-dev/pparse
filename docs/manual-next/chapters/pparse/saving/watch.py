import os

from thirdparty.pparse.cbor import Span
from thirdparty.pparse.discovery import Discovery
from thirdparty.pparse.driver import Driver
from thirdparty.pparse.scanner import ScanPolicy
from thirdparty.pparse.sources import SourceSet
from thirdparty.pparse.store import Store

found = Discovery()
for folder in os.environ["PPARSE_PLUGINS"].split(":"):
    found.add_directory(folder)
store, sources = Store(), SourceSet()
driver = Driver(store, found.scan().plugin_set()[0], sources, ScanPolicy())

whole = open("report.json", "rb").read()
with open("arriving.json", "wb") as f:
    f.write(whole[:20])

source = sources.add_file(store, "arriving.json", growing=True)
root = driver.add_root("json", None, None, Span(source, 0, len(whole)))
driver.load(root)
for end in (30, len(whole)):
    members = store.children(store.children(root)[0])
    print(driver.run_state(root), [store.node(m).value for m in members])
    with open("arriving.json", "ab") as f:
        f.write(whole[len(open("arriving.json", "rb").read()):end])
    sources.refresh(store, source)
    if end == len(whole):
        sources.seal(store, source)
    driver.source_changed(source)
    driver.resume()
members = store.children(store.children(root)[0])
print(driver.run_state(root), [store.node(m).value for m in members])
