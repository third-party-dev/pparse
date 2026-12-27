"""Hunting in a bucket (source_s3.py), only ever against a server that this test starts on this computer. It checks each signature by itself, gives short pages, and can go wrong.

The hunts need the command with hunting and sources, as those in test_memory.py."""

import hashlib
import hmac
import os
import stat
import subprocess
import sys
import threading
import unittest
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import quote_from_bytes, unquote_to_bytes
from xml.sax.saxutils import escape

from tests.test_hunt_buried import BURY
from tests.test_hunt_inside import foreign, tarred, zipped
from tests.test_memory import HERE, MISSING, READY, Hunts
from thirdparty.pparse.memory import inside
from thirdparty.pparse.source_process import SourceError
from thirdparty.pparse.source_s3 import S3, Keys, names_of, signed

ACCESS, SECRET, TOKEN = "TESTACCESS", "test/secret+0123456789", "test-token-987"


class Store(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *args):
        pass

    def reply(self, status, body=b"", **headers):
        self.send_response(status)
        for k, v in {"Content_Length": str(len(body)), **headers}.items():
            self.send_header(k.replace("_", "-"), v)
        self.end_headers()
        if self.command != "HEAD":
            self.wfile.write(body)

    def allowed(self):
        """Written from the description of the signature and not from the source."""
        s, h = self.server, self.headers
        if not s.private:
            return "Authorization" not in h
        given = h.get("Authorization", "")
        if not given.startswith("AWS4-HMAC-SHA256 ") or h.get("x-amz-security-token") != TOKEN:
            return False
        parts = dict(p.split("=", 1) for p in given.split(" ", 1)[1].split(","))
        who, day, region, service, last = parts["Credential"].split("/")
        names = parts["SignedHeaders"].split(";")
        if who != ACCESS or not {"host", "x-amz-date", "x-amz-content-sha256", "x-amz-security-token"} <= set(names):
            return False
        path, _, query = self.path.partition("?")
        asked = "\n".join([self.command, path, query, *("%s:%s" % (n, h[n]) for n in names), "", ";".join(names), h["x-amz-content-sha256"]])
        text = "\n".join(["AWS4-HMAC-SHA256", h["x-amz-date"], "/".join((day, region, service, last)), hashlib.sha256(asked.encode()).hexdigest()])
        key = ("AWS4" + SECRET).encode()
        for part in (day, region, service, last):
            key = hmac.new(key, part.encode(), "sha256").digest()
        return hmac.compare_digest(hmac.new(key, text.encode(), "sha256").hexdigest(), parts["Signature"])

    def do_HEAD(self):
        self.do_GET()

    def do_GET(self):
        s = self.server
        s.asked.append((self.command, self.path, dict(self.headers)))
        if not self.allowed():
            return self.reply(403)
        path, _, query = self.path.partition("?")
        bucket, _, key = path[1:].partition("/")
        if bucket != "bucket":
            return self.reply(404)
        if not key:
            return self.names(dict(p.split("=", 1) for p in query.split("&")))
        key = unquote_to_bytes(key)
        if key not in s.objects:
            return self.reply(404)
        data = s.objects[key]
        tag = '"%s"' % hashlib.md5(data).hexdigest()
        if self.command == "HEAD":
            s.after_head(key)
            return self.reply(200, data, ETag=tag)
        if self.headers.get("If-Match") != tag:
            return self.reply(412)
        first, last = (int(n) for n in self.headers["Range"][len("bytes=") :].split("-"))
        self.reply(206, data[first : last + 1], Content_Range="bytes %d-%d/%d" % (first, last, len(data)))

    def names(self, query):
        prefix = unquote_to_bytes(query.get("prefix", ""))
        keys = sorted(k for k in self.server.objects if k.startswith(prefix))
        at = int(query.get("continuation-token", "0"))
        most = min(self.server.page, int(query["max-keys"]))
        rows = "".join("<Contents><Key>%s</Key><LastModified>2026-01-02T03:04:05.000Z</LastModified><Size>%d</Size></Contents>" % (escape(quote_from_bytes(k, "/")), len(self.server.objects[k])) for k in keys[at : at + most])
        more = "<IsTruncated>true</IsTruncated><NextContinuationToken>%d</NextContinuationToken>" % (at + most) if at + most < len(keys) else "<IsTruncated>false</IsTruncated>"
        self.reply(200, ('<?xml version="1.0"?><ListBucketResult xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><EncodingType>url</EncodingType>%s%s</ListBucketResult>' % (rows, more)).encode())


def store(test, objects, private=True, page=2):
    server = ThreadingHTTPServer(("127.0.0.1", 0), Store)
    server.daemon_threads = True
    server.objects, server.private, server.page, server.asked, server.after_head = objects, private, page, [], lambda key: None
    threading.Thread(target=server.serve_forever, args=(0.05,), daemon=True).start()
    test.addCleanup(server.server_close)
    test.addCleanup(server.shutdown)
    return server


@unittest.skipUnless(READY, MISSING)
@unittest.skipIf(os.name == "nt", "the source is a script")
class Bucket(Hunts):
    def setUp(self):
        super().setUp()
        program = os.path.join(self.folder, "pparse-source-s3")
        with open(program, "w") as f:
            f.write("#!/bin/sh\ncd '%s' && exec '%s' -m thirdparty.pparse.source_s3\n" % (os.path.join(HERE, ".."), sys.executable))
        os.chmod(program, stat.S_IRWXU)
        self.keys = os.path.join(self.folder, "keys")
        self.credentials("# for the test\naccess-key = %s\nsecret-key=%s\n\nsession-token=%s\n" % (ACCESS, SECRET, TOKEN))
        self.env = {k: v for k, v in os.environ.items() if not k.startswith(("AWS_", "PPARSE_CREDENTIALS_")) and not k.lower().endswith("_proxy")}

    def credentials(self, text):
        with open(self.keys, "w") as f:
            f.write(text)

    def start(self, objects, **more):
        server = store(self, objects, **more)
        self.env["AWS_ENDPOINT_URL"] = "http://127.0.0.1:%d" % server.server_port
        if server.private:
            self.env["PPARSE_CREDENTIALS_S3"] = self.keys
        return server

    def run_it(self, *args):
        """Both hosts, which say the same; and nobody says what only the store may know."""
        where = [a for p in [*BURY.PLUGINS[False], self.folder] for a in ("--plugins", p)] + (["--no-catalog"] if args[0] == "hunt" else [])
        python = [sys.executable, os.path.join(HERE, "..", "..", "tools", "pparse_python")]
        rust, other = (subprocess.run([*c, *args, *where], capture_output=True, env=self.env) for c in ([BURY.PPARSE], python))
        for out in (rust.stdout, rust.stderr, other.stdout, other.stderr):
            for secret in (ACCESS, SECRET, TOKEN, "Signature"):
                self.assertNotIn(secret.encode(), out)
        self.assertEqual((other.returncode, other.stdout, other.stderr), (rust.returncode, rust.stdout, rust.stderr))
        return rust

    def zoo(self):
        return {
            b"a/bundle.zip": zipped([("m/x.json", b"[1, 2]"), ("notes.bin", foreign(700) + self.archive)]),
            b"a/deep/twice.tar": tarred([("one", self.archive), ("two", b"nothing")]),
            b"caf\xe9 #1?.zip": self.archive,
            b"disk": foreign(4096) + self.archive + foreign(500),
            b"empty": b"",
            b"plus+and%20.json": b'{"b": 2}',
        }

    def test_a_bucket_is_like_the_folder_it_was_filled_from(self):
        objects = self.zoo()
        for name, data in objects.items():
            self.file(name, data)
        # What a console makes for a folder is no file.
        server = self.start({**objects, b"a/": b""})

        def findings(records):
            """All that is said of each file, by its name. Only numbers and the ways to it differ."""
            names, out = {}, {}
            for r in records:
                if r["record"] == "file":
                    way = r["path"][len(start) :].lstrip("/")
                    names[r["id"]] = unquote_to_bytes(way)
                    out[names[r["id"]]] = [(r["size"],)]
                elif r["record"] in ("finding", "content", "left", "range"):
                    of = names.get(r["parent"], names.get(r["parent"].partition(":")[0]))
                    if "id" in r:
                        names[r["id"]] = of
                    out[of].append(tuple(sorted((k, str([w.partition(".")[2] for w in v] if k == "by" else v)) for k, v in r.items() if k not in ("id", "parent", "path"))) + (r.get("path", "").partition("#")[2],))
            return out

        start = "file://" + self.top
        folder = findings(self.records(self.top))
        start = "s3:bucket"
        records = self.records("s3:bucket")
        self.assertEqual(findings(records), folder)
        self.assertEqual(set(folder), set(objects))
        self.assertEqual((records[1]["record"], records[1]["path"], records[-1]["files"]), ("source", "s3:bucket", len(objects)))
        lists = [p for _, p, _ in server.asked if "list-type=2" in p]
        self.assertTrue(any("continuation-token=" in p for p in lists))
        # What the report names can be asked for again, by its name alone.
        for r in records:
            if r["record"] == "file" and r["size"]:
                name = unquote_to_bytes(r["path"][len("s3:bucket/") :])
                self.assertEqual(self.run_it("get", r["path"], "--bytes").stdout, objects[name])

    def test_a_prefix_and_an_object(self):
        self.start(self.zoo(), private=False)
        self.assertEqual([r["path"] for r in self.records("s3:bucket/a/") if r["record"] == "file"], ["s3:bucket/a/bundle.zip", "s3:bucket/a/deep/twice.tar"])
        found = self.found(self.records("s3:bucket/disk"))
        self.assertEqual(found, [("0x1000", len(self.archive), "zip")])

    def test_what_changes_is_begun_again(self):
        server = self.start({b"x.zip": self.archive})
        new, times = zipped([("y.json", b"[3, 4, 5]")]), []

        def change(key):
            # Between HEAD and GET, but not for ever.
            times.append(1)
            if len(times) % 8 < limit:
                server.objects[key] = new if server.objects[key] == self.archive else self.archive

        server.after_head, limit = change, 0
        self.assertEqual(self.records("s3:bucket")[-1]["files"], 1)
        limit = 8
        text = self.run_it("hunt", "s3:bucket")
        self.assertEqual(text.returncode, 1)
        self.assertIn(b"x.zip  not read: it changed 4 times while it was read\n", text.stdout)

    def test_credentials(self):
        self.start({b"x": b"1"})
        del self.env["PPARSE_CREDENTIALS_S3"]
        self.assertIn(b"without credentials", self.run_it("hunt", "s3:bucket").stderr)
        self.env["PPARSE_CREDENTIALS_S3"] = self.keys
        for text, said in (("access-key=%s\n%s\n" % (ACCESS, SECRET), b"line 2 of its credentials is not NAME=VALUE"), ("secret-key=%s\n" % SECRET, b"they are access-key and secret-key"), ("access-key=%s\nsecret-key=wrong\n" % ACCESS, b"the store refuses it")):
            self.credentials(text)
            r = self.run_it("hunt", "s3:bucket")
            self.assertEqual((r.returncode, r.stdout), (2, b""))
            self.assertIn(said, r.stderr)
        os.remove(self.keys)
        self.assertIn(b"the file with its credentials can't be read", self.run_it("hunt", "s3:bucket").stderr)

    def test_what_is_not_there(self):
        self.start({b"x": b"1"}, private=False)
        for locator in ("s3:bucket/none", "s3:other", "s3:Not_A_Bucket", "s3:bucket/x?y"):
            r = self.run_it("hunt", locator)
            self.assertEqual((r.returncode, r.stdout), (2, b""), locator)
        self.assertIn(b"it holds names and no bytes", self.run_it("get", "s3:bucket").stderr)


class Parts(unittest.TestCase):
    """What needs no command."""

    def test_signatures_that_amazon_published(self):
        # "Signature Calculations for the Authorization Header" in the documentation of S3, with the keys that it made up.
        keys, when = Keys("AKIAIOSFODNN7EXAMPLE", b"wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY", None), "20130524T000000Z"
        host = {"Host": "examplebucket.s3.amazonaws.com"}
        for path, query, more, want in (
            ("/test.txt", "", {"Range": "bytes=0-9"}, "f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41"),
            ("/", "max-keys=2&prefix=J", {}, "34b48302e7b5fa45bde8084f4b7868a86f0a534bc59db6670ed5711ef69dc6f7"),
        ):
            self.assertTrue(signed(keys, "us-east-1", path, query, {**host, **more}, when)["Authorization"].endswith("Signature=" + want))

    def test_a_list_from_a_hostile_store(self):
        page = b"<R><EncodingType>url</EncodingType><Contents><Key>a%FF+b</Key><Size>-1</Size><LastModified>x</LastModified><Owner><Key>no</Key></Owner></Contents></R>"
        self.assertEqual(names_of(page), ([(b"a\xff b", None, None)], None))
        with self.assertRaises(ValueError):
            names_of(b'<!DOCTYPE R [<!ENTITY a "b">]><R>&a;</R>')

    def test_keys_are_not_sent_in_the_open(self):
        source = S3({"AWS_ENDPOINT_URL": "http://store.invalid"})
        with self.assertRaises(SourceError) as e:
            source.answer("open", [["locator", "s3:bucket/x"], [], [["access-key", b"a"], ["secret-key", b"b"]]], threading.Event())
        self.assertEqual(e.exception.code, "credentials")

    def test_the_locator_of_a_name(self):
        for name, want in ((b"a/b c", "s3:b/a/b%20c"), (b"\xff#?%", "s3:b/%FF%23%3F%25"), (b"a/", "s3:b/a%2F"), (b"/x", "s3:b//x")):
            self.assertEqual((inside("s3:b", name), inside("s3:b/", name)), (want, want))


if __name__ == "__main__":
    unittest.main()
