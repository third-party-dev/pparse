import sys,struct,json,tarfile,io,gzip,zipfile
def tar(items):
    b=io.BytesIO(); t=tarfile.open(fileobj=b,mode='w',format=tarfile.USTAR_FORMAT)
    for n,c in items:
        i=tarfile.TarInfo(n); i.size=len(c); t.addfile(i,io.BytesIO(c))
    t.close(); return b.getvalue()
h=json.dumps({"layer1.weight":{"dtype":"F32","shape":[4,8],"data_offsets":[0,128]},"layer1.bias":{"dtype":"F32","shape":[8],"data_offsets":[128,160]}},separators=(',',':')).encode()
h+=b' '*(-len(h)%8)
st=struct.pack('<Q',len(h))+h+b''.join(struct.pack('<f',(i-20)*0.0371) for i in range(40))
d="{'descr': '<f4', 'fortran_order': False, 'shape': (6, 8), }".encode(); d+=b' '*(-(len(d)+11)%64)+b'\n'
npy=b'\x93NUMPY\x01\x00'+struct.pack('<H',len(d))+d+b''.join(struct.pack('<f',(i%8)*0.5) for i in range(48))
z=io.BytesIO(); f=zipfile.ZipFile(z,'w',zipfile.ZIP_DEFLATED); zi=zipfile.ZipInfo('mean.npy'); zi.compress_type=8; f.writestr(zi,npy); f.close()
open(sys.argv[1],'wb').write(gzip.compress(tar([("config.json",b'{"model_type":"tiny","layers":1}\n'),("model.safetensors",st),("stats.npz",z.getvalue())]),mtime=0))
