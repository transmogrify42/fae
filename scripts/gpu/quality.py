# quality.py PICTURES : how close what the viewer shows is to the original video
import os,sys,subprocess,numpy as np
SIZE=1920*1080*4
data=open(sys.argv[1],'rb'); frames=[]
while len(h:=data.read(4))==4: frames.append((int.from_bytes(h,'little'),np.frombuffer(data.read(SIZE),np.uint8).reshape(1080,1920,4)[60:,:,:3].astype(float)))
def source(n,matrix):
    # As mpv converts it. ffmpeg's own way differs so much from that, that even a perfect picture had only 45 dB. It has 57 now.
    convert=f'setparams=range=tv:color_primaries=bt709:color_trc=bt709:colorspace={matrix},zscale=matrix=gbr:range=full:filter=bilinear:chromalin=left,format=gbrp,format=bgr0'
    out=subprocess.run(['ffmpeg','-v','error','-ss',f'{(n+.5)/60-1/60 if n else 0:.4f}','-i',os.path.join(os.path.dirname(os.path.abspath(__file__)),'video.mp4'),'-frames:v','1','-vf',convert,'-f','rawvideo','-'],capture_output=True).stdout
    return np.frombuffer(out,np.uint8).reshape(1080,1920,4)[:,:,:3].astype(float)
def psnr(a,b): return 10*np.log10(255**2/max(((a-b)**2).mean(),1e-9))
def code(p):
    c=sum((p[24,i*48+24].mean()>128)<<i for i in range(12)); g=int(c); m=g>>1
    while m: g^=m; m>>=1
    return g
L=np.array([.0722,.7152,.2126]); y=[];c=[]
for n,p in frames:
    best=None
    for matrix in ('bt709','smpte170m'):
        s=source(n,matrix)
        if code(s)!=n: print('wrong frame',n,code(s)); continue
        s=s[60:]; v=(psnr(p@L,s@L),psnr(p,s))
        if best is None or v>best: best=v
    if best: y.append(best[0]);c.append(best[1])
print(f'light {np.mean(y):.1f} dB (worst {min(y):.1f}), all colors {np.mean(c):.1f} dB, {len(y)} pictures')
