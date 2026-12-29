#!/usr/bin/env python3
"""Makes fixtures/dex/tiny.dex, Android bytecode that does nothing: python3 fixtures/generators/dex.py. It needs `smali` (Debian: smali), and what it writes is committed encoded, by
tools/xor_fixtures.py."""

import json
import os
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))

#: A file that an array of the code holds.
MODEL = json.dumps({"weights": list(range(100))}).encode()

SMALI = {
    "Model": """.class public final Lorg/example/tiny/Model;
.super Ljava/lang/Object;
.source "Model.java"
.implements Ljava/lang/Runnable;
.implements Ljava/io/Closeable;
.field public static final NAME:Ljava/lang/String; = "assets/model.tflite"
.field static final SIZE:J = -0x123456789L
.field static final SCALE:F = 0.5f
.field static final RATE:D = -1.25
.field static final LETTER:C = '\\u00e9'
.field static final SMALL:B = -0x2t
.field static final READY:Z = true
.field static final TYPE:Ljava/lang/Class; = Lorg/tensorflow/lite/Interpreter;
.field static final NOTHING:Ljava/lang/Object; = null
.field static final LAST:I = 0x7
.field private count:I
.field protected volatile transient text:[[Ljava/lang/String;
.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
.method static weights()[B
    .registers 2
    const/16 v0, 0x%x
    new-array v0, v0, [B
    fill-array-data v0, :data
    return-object v0
    :data
    .array-data 1
%s
    .end array-data
.end method
.method static choose(I)I
    .registers 1
    packed-switch p0, :table
    const/4 p0, 0x0
    :one
    return p0
    :table
    .packed-switch 0x5
        :one
        :one
        :one
    .end packed-switch
.end method
.method public native synchronized run()V
.end method
.method public varargs close()V
    .registers 1
    return-void
.end method
.method public final add(IJLjava/lang/String;[F)J
    .registers 7
    return-wide p2
.end method
"""
    % (len(MODEL), "\n".join("        %s" % " ".join("0x%xt" % b for b in MODEL[i : i + 16]) for i in range(0, len(MODEL), 16))),
    "Texts": """.class interface abstract annotation Lorg/example/tiny/Texts;
.super Ljava/lang/Object;
.implements Ljava/lang/annotation/Annotation;
.field public static final A:Ljava/lang/String; = "gr\\u00fc\\u00df \\ud83d\\ude00 \\u0000 end"
.method public abstract value()[Ljava/lang/String;
.end method
""",
}


def make(smali=SMALI, api=None):
    """The bytes of a file with these classes."""
    with tempfile.TemporaryDirectory() as d:
        paths = []
        for name, text in smali.items():
            paths.append(os.path.join(d, name + ".smali"))
            with open(paths[-1], "w", encoding="utf-8") as f:
                f.write(text)
        out = os.path.join(d, "out.dex")
        subprocess.run(["smali", "assemble", "-j", "1", *(["--api", str(api)] if api else []), "-o", out, *paths], check=True)
        with open(out, "rb") as f:
            return f.read()


def main():
    folder = os.path.join(HERE, "..", "dex")
    os.makedirs(folder, exist_ok=True)
    path = os.path.join(folder, "tiny.dex")
    with open(path, "wb") as f:
        f.write(make())
    subprocess.run([sys.executable, os.path.join(HERE, "..", "..", "tools", "xor_fixtures.py"), "encode", path, "--remove"], check=True)


if __name__ == "__main__":
    main()
