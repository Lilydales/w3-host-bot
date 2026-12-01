import struct, zlib, bz2
def _table():
    t=[0]*0x500; seed=0x00100001
    for i in range(0x100):
        idx=i
        for _ in range(5):
            seed=(seed*125+3)%0x2AAAAB; t1=(seed&0xFFFF)<<16
            seed=(seed*125+3)%0x2AAAAB; t2=seed&0xFFFF
            t[idx]=t1|t2; idx+=0x100
    return t
T=_table()
def h(s,typ):
    s1=0x7FED7FED; s2=0xEEEEEEEE
    for c in s.upper().encode():
        s1=(T[(typ<<8)+c]^(s1+s2))&0xFFFFFFFF
        s2=(c+s1+s2+(s2<<5)+3)&0xFFFFFFFF
    return s1
def decrypt(data,key):
    out=bytearray(); s2=0xEEEEEEEE
    for i in range(0,len(data)-len(data)%4,4):
        s2=(s2+T[0x400+(key&0xFF)])&0xFFFFFFFF
        v=struct.unpack_from('<I',data,i)[0]
        v=(v^(key+s2))&0xFFFFFFFF
        key=((((~key)<<0x15)+0x11111111)|(key>>0x0B))&0xFFFFFFFF
        s2=(v+s2+(s2<<5)+3)&0xFFFFFFFF
        out+=struct.pack('<I',v)
    return bytes(out)+data[len(data)-len(data)%4:]
class MPQ:
    def __init__(self,path):
        self.b=open(path,'rb').read()
        self.base=self.b.find(b'MPQ\x1a')
        (_,hs,size,ver,ss,ht,bt,hn,bn)=struct.unpack_from('<4sIIHHIIII',self.b,self.base)
        self.sector=512<<ss
        raw=self.b[self.base+ht:self.base+ht+hn*16]
        d=decrypt(raw,h('(hash table)',3)); self.hash=[struct.unpack_from('<IIHHI',d,i*16) for i in range(hn)]
        raw=self.b[self.base+bt:self.base+bt+bn*16]
        d=decrypt(raw,h('(block table)',3)); self.block=[struct.unpack_from('<IIII',d,i*16) for i in range(bn)]
    def find(self,name):
        a,b2=h(name,1),h(name,2); n=len(self.hash); i=h(name,0)%n
        for _ in range(n):
            ha,hb,loc,plat,bi=self.hash[i]
            if bi==0xFFFFFFFF: return None
            if ha==a and hb==b2 and bi<len(self.block): return bi
            i=(i+1)%n
    def _dec(self,data,expected):
        if len(data)==expected: return data
        m=data[0]; d=data[1:]
        if m&0x10: d=bz2.decompress(d); m&=~0x10
        if m&0x02: d=zlib.decompress(d); m&=~0x02
        if m&0x08: raise ValueError('pkware implode')
        if m: raise ValueError('compression %x'%data[0])
        return d
    def read(self,name):
        bi=self.find(name)
        if bi is None: return None
        off,csize,fsize,flags=self.block[bi]
        if not flags&0x80000000: return None
        p=self.base+off; raw=self.b[p:p+csize]
        key=None
        if flags&0x10000:
            key=h(name.replace('/','\\').split('\\')[-1],3)
            if flags&0x20000: key=((key+off)^fsize)&0xFFFFFFFF
        if flags&0x01000000:
            if key is not None: raw=decrypt(raw,key)
            return self._dec(raw,fsize) if flags&0x200 else raw
        if not flags&0x200 and not flags&0x100:
            return decrypt(raw,key) if key is not None else raw
        n=(fsize+self.sector-1)//self.sector
        tab=raw[:(n+1)*4]
        if key is not None: tab=decrypt(tab,(key-1)&0xFFFFFFFF)
        offs=struct.unpack_from('<%dI'%(n+1),tab)
        out=b''
        for i in range(n):
            s=raw[offs[i]:offs[i+1]]
            if key is not None: s=decrypt(s,(key+i)&0xFFFFFFFF)
            exp=min(self.sector,fsize-i*self.sector)
            out+=self._dec(s,exp) if flags&0x200 else s
        return out
