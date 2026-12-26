import sys
b=open(sys.argv[1],'rb').read(); i=8
def leb(i):
    r=s=0
    while True:
        c=b[i]; i+=1; r|=(c&127)<<s; s+=7
        if c<128: return r,i
imports=[];exports=[]
while i<len(b):
    sid=b[i]; i+=1; n,i=leb(i); end=i+n
    if sid in(2,7):
        cnt,j=leb(i)
        for _ in range(cnt):
            if sid==2:
                l,j=leb(j); m=b[j:j+l]; j+=l; l,j=leb(j); f=b[j:j+l]; j+=l; imports.append((m,f)); break
            l,j=leb(j); nm=b[j:j+l].decode(); j+=l; kind=b[j]; j+=1; _,j=leb(j); exports.append((nm,kind))
    i=end
print("imports",imports); print("exports",exports)
