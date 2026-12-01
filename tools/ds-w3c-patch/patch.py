"""Reference patcher: makes a W3C-mode copy of a Direct Strike map.

See README.md in this folder. Never overwrites the original map.
"""
import os, sys, struct, zlib, hashlib
sys.path.insert(0,os.path.dirname(os.path.abspath(__file__)))
from mpq import MPQ, h, decrypt, T

def encrypt(data,key):
    out=bytearray(); s2=0xEEEEEEEE
    for i in range(0,len(data),4):
        s2=(s2+T[0x400+(key&0xFF)])&0xFFFFFFFF
        v=struct.unpack_from('<I',data,i)[0]
        e=(v^(key+s2))&0xFFFFFFFF
        key=((((~key)<<0x15)+0x11111111)|(key>>0x0B))&0xFFFFFFFF
        s2=(v+s2+(s2<<5)+3)&0xFFFFFFFF
        out+=struct.pack('<I',e)
    return bytes(out)

FLO_OLD=(b'function EFa takes nothing returns nothing\r\n'
         b'if GetPlayerName(Player(23)) == "FLO" then\r\n'
         b'set Tn=true\r\n'
         b'endif\r\n'
         b'endfunction\r\n')
FLO_NEW=(b'function EFa takes nothing returns nothing\r\n'
         b'set Tn=true\r\n'
         b'endfunction\r\n')
SIX_OLD=(b'function KFa takes nothing returns nothing\r\n'
         b'if Tn == true and GFa() != 6 then\r\n'
         b'call HFa()\r\n'
         b'endif\r\n'
         b'endfunction\r\n')
SIX_NEW=(b'function KFa takes nothing returns nothing\r\n'
         b'endfunction\r\n')

def patch(src, dst, allow_fewer):
    m=MPQ(src)
    j=m.read('war3map.j')
    assert j.count(FLO_OLD)==1, 'FLO check not found (different map version?)'
    j=j.replace(FLO_OLD,FLO_NEW)
    if allow_fewer:
        assert j.count(SIX_OLD)==1, '6-player check not found'
        j=j.replace(SIX_OLD,SIX_NEW)
    b=m.b; base=m.base
    (_,hs,size,ver,ss,ht,bt,hn,bn)=struct.unpack_from('<4sIIHHIIII',b,base)
    # Build the new war3map.j: zlib-compressed sectors with an offset table.
    n=(len(j)+m.sector-1)//m.sector
    sectors=[]
    for i in range(n):
        chunk=j[i*m.sector:(i+1)*m.sector]
        c=b'\x02'+zlib.compress(chunk,9)
        sectors.append(c if len(c)<len(chunk) else chunk)
    offs=[(n+1)*4]
    for s in sectors: offs.append(offs[-1]+len(s))
    filedata=struct.pack('<%dI'%(n+1),*offs)+b''.join(sectors)
    data_end=ht  # the original file data ends where the hash table starts
    new_off=data_end
    hash_raw=b[base+ht:base+ht+hn*16]
    blocks=[list(x) for x in m.block]
    bi=m.find('war3map.j')
    blocks[bi]=[new_off,len(filedata),len(j),0x80000200]
    new_ht=new_off+len(filedata)
    new_bt=new_ht+len(hash_raw)
    block_raw=b''.join(struct.pack('<IIII',*x) for x in blocks)
    block_enc=encrypt(block_raw,h('(block table)',3))
    total=new_bt+len(block_enc)
    header=struct.pack('<4sIIHHIIII',b'MPQ\x1a',hs,total,ver,ss,new_ht,new_bt,hn,bn)
    out=b[:base]+header+b[base+32:base+data_end]+filedata+hash_raw+block_enc
    open(dst,'wb').write(out)
    # Verify: every file reads back identically except war3map.j, which reads back patched.
    check=MPQ(dst)
    assert check.read('war3map.j')==j
    for i,(o,c,f,fl) in enumerate(m.block):
        if i!=bi and fl&0x80000000:
            assert check.block[i]==m.block[i]
    return j

if __name__=='__main__':
    # Usage: python patch.py "Direct Strike 6.5.13f.w3x" [--any-size]
    import os
    if len(sys.argv) < 2:
        sys.exit('usage: patch.py <map.w3x> [--any-size]')
    src=sys.argv[1]
    allow='--any-size' in sys.argv[2:]
    stem=os.path.splitext(os.path.basename(src))[0]
    dst=os.path.join(os.path.dirname(os.path.abspath(src)), stem+(' W3C any-size.w3x' if allow else ' W3C.w3x'))
    if os.path.abspath(dst)==os.path.abspath(src):
        sys.exit('refusing to overwrite the original map')
    patch(src,dst,allow)
    print('wrote', dst, hashlib.sha256(open(dst,'rb').read()).hexdigest())
