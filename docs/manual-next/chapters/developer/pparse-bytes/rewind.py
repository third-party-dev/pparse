"""Reads a few bytes at some places of a compressed file, and says what each one cost."""
import os

from thirdparty.pparse.discovery import Discovery
from thirdparty.pparse.driver import Driver, MaxDepth
from thirdparty.pparse.sources import SourceSet
from thirdparty.pparse.store import Extent, Store

found, store, files = Discovery(), Store(), SourceSet()
for folder in os.environ["PPARSE_PLUGINS"].split(":"):
    found.add_directory(folder)
driver = Driver(store, found.scan().plugin_set()[0], files, MaxDepth(0))
file = files.add_file(store, "letters.gz")
driver.load(driver.add_root("gzip", None, None, Extent(file, 0, files.length(file))))

data, MIB = 2, 1 << 20  # source 1 is the file, source 2 what is packed in it
was = driver.derived_stats(data)
done, restarts = was.decoded, was.resumes
print("opened: %d MiB decoded, %d checkpoints" % (done / MIB, len(store.source(data).checkpoints)))
for at in (60, 20, 21, 63):
    text = driver.read_range(Extent(data, at * MIB, 14))
    now = driver.derived_stats(data)
    print("at %d MiB: %r, %4.1f MiB decoded, %d restarts" % (at, text.decode(), (now.decoded - done) / MIB, now.resumes - restarts))
    done, restarts = now.decoded, now.resumes
