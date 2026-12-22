import ctypes as c,os,time,sys,json,tempfile,contextlib,struct,select,socket,stat,fcntl
from ctypes import c_int as I,c_uint as U,c_uint64 as H,c_void_p as P,c_char_p as S,c_float as F,c_bool as B,byref,sizeof
from pathlib import Path
class Active(c.Structure):
 _fields_=[('active',B),('origin',H)]
class Analog(c.Structure):
 _fields_=Active._fields_+[('x',F),('rest',F*6)]
class Digital(c.Structure):
 _fields_=Active._fields_+[('state',B),('change',B),('time',F)]
class Set(c.Structure):
 _fields_=[('set',H),('dev',H),('secondary',H),('pad',U),('prio',I)]
class Bone(c.Structure):
 _fields_=[('pos',F*4),('q',F*4)]
def check(err):
 if err: raise RuntimeError(err)
def manifest(folder):
 m={'action_sets':[dict(name='/actions/measure',usage='single')],'actions':[],'default_bindings':[dict(controller_type='frame_controller',binding_url='frame.json')]}
 b=dict(skeleton=[],sources=[])
 for side in ['left','right']:
  base='/actions/measure/in/'+side+'_'
  src='/user/hand/'+side+'/input/'
  m['actions'].append(dict(name=base+'hand',type='skeleton',skeleton='/skeleton/hand/'+side,requirement='optional'))
  b['skeleton'].append(dict(path=src+'skeleton/'+side,output=base+'hand'))
  for finger in ['trigger','grip']:
   for mode,key,typ in [('trigger','pull','vector1'),('button','touch','boolean'),('button','click','boolean')]:
    name=base+finger+'_'+key
    m['actions'].append(dict(name=name,type=typ,requirement='optional'))
    if key=='click': b['sources'][-1]['inputs'][key]=dict(output=name)
    else:b['sources'].append(dict(path=src+finger,mode=mode,inputs={key:dict(output=name)}))
 (folder/'frame.json').write_text(json.dumps(dict(controller_type='frame_controller',name='Frame diagnostic',bindings={'/actions/measure':b})))
 path=folder/'actions.json'
 path.write_text(json.dumps(m))
 return path

ROOT=Path.home()/'.local/share/frame-finger-release/state/settings-ui'
ZERO=bytes(992)
MAGIC=b'FrameCurl-1\n'

def header(mode,flags,stamp):
 # Use the reserved bytes as a wrapping millisecond clock. Zero means
 # a legacy packet. No synchronized PC/headset wall clocks are required.
 return struct.pack('<4sBBH',b'FC01',mode,flags,(stamp//1_000_000)%65535+1)

# Accept only fresh arrivals. Hold an already validated hand for a short
# scheduling gap while the driver still reports that hand as live.
HAND_HOLD_NS=90_000_000
class Frames:
 def __init__(self):
  self.mode=0
  self.hands=[None,None]
  self.latest=0

 def add(self,data,now):
  if len(data)!=1008:return
  stamp,mode,side=struct.unpack_from('<QBB',data)
  if not 0<=now-stamp<45_000_000 or side>1 or not 0<mode<=14 or mode&3==3:return
  if stamp<self.latest and mode!=self.mode:return
  if mode!=self.mode:
   self.hands=[None,None]
   self.mode=mode
  if self.hands[side] and stamp<=self.hands[side][0]:return
  self.hands[side]=(stamp,data[16:])
  self.latest=max(self.latest,stamp)

 def packet(self,now,mask):
  flags=0
  output=[ZERO,ZERO]
  for i,item in enumerate(self.hands):
   if item and 0<=now-item[0]<HAND_HOLD_NS and mask&(1<<i):
    flags|=1<<i
    output[i]=item[1]
   else:self.hands[i]=None
  return header(self.mode,flags,self.latest if flags else now)+b''.join(output)

def driver():
 try:
  path=ROOT/'curl-status.txt'
  fields=dict(item.split('=',1) for item in path.read_text().split() if '=' in item)
  if not 0<=time.time()-path.stat().st_mtime<1.6:return None
  return fields
 except OSError:return None

def direct(stream,root):
 # Only the authenticated Steam Link relay (or the explicit local CLI)
 # starts this per-user receiver. Stale sockets are reclaimed under a lock.
 uid=os.getuid()
 info=root.stat()
 if info.st_uid!=uid or info.st_mode&0o077:raise PermissionError()
 path=root/'framecurl-v1.sock'
 with (root/'framecurl-v1.lock').open('a') as lock,socket.socket(socket.AF_UNIX,socket.SOCK_DGRAM) as sock:
  fcntl.flock(lock,fcntl.LOCK_EX|fcntl.LOCK_NB)
  if path.exists():
   if not stat.S_ISSOCK(path.lstat().st_mode) or path.lstat().st_uid!=uid:raise PermissionError()
   path.unlink()
  sock.setblocking(False)
  sock.setsockopt(socket.SOL_SOCKET,socket.SO_PASSCRED,1)
  sock.bind(str(path))
  try:
   stream.write(MAGIC)
   stream.flush()
   frames=Frames()
   tick=last=sent=pid=mask=0
   last_flags=0
   while True:
    now=time.monotonic_ns()
    if now>=tick:
     tick=now+100_000_000
     status=driver() or {}
     current=int(status.get('pid',0))
     if current!=pid:
      pid=current
      frames=Frames()
     mask=int(status.get('hands',0)) if status.get('live')=='true' and status.get('linked')=='true' else 0
     if not mask:frames.mode=int(status.get('mode',0))&15
    for _ in range(32):
     try:
      data,anc,_,_=sock.recvmsg(1009,socket.CMSG_SPACE(12))
     except BlockingIOError:break
     if any(lev==socket.SOL_SOCKET and typ==socket.SCM_CREDENTIALS and struct.unpack('3i',v)[:2]==(pid,uid) for lev,typ,v in anc):
      frames.add(data,time.monotonic_ns())
    now=time.monotonic_ns()
    packet=frames.packet(now,mask)
    flags=packet[5]
    # Publish only on a new submission, change of hand availability, or
    # an idle heartbeat. Never extend the lifetime of a frozen pair.
    if flags!=last_flags or (flags and frames.latest!=sent) or (not flags and now-last>=50_000_000):
     stream.write(packet)
     stream.flush()
     last=now
     last_flags=flags
     sent=frames.latest
    # Drain both hands together on a stable cadence without sending bursts.
    if flags:
     time.sleep(.009)
    else:
     select.select([sock],[],[],.01)
  finally:
   path.unlink(missing_ok=True)

def legacy():
 runtime=Path(json.loads((Path.home()/'.config/openvr/openvrpaths.vrpath').read_text())['runtime'][0])
 lib=c.CDLL(str(runtime/'bin/linuxarm64/libopenvr_api.so'))
 err=I()
 lib.VR_InitInternal(byref(err),3)
 check(err.value)
 try:
  with tempfile.TemporaryDirectory(prefix='framecurl-link-') as tmp:
   lib.VR_GetGenericInterface.restype=c.POINTER(P)
   # SteamVR can expose several client interfaces. The 010 table predates the two eye queries.
   table=None
   for api,ref_slot,bones_slot in [('012',17,19),('011',17,19),('010',15,17)]:
    err.value=0
    candidate=lib.VR_GetGenericInterface(('FnTable:IVRInput_'+api).encode('ascii'),byref(err))
    if candidate and not err.value and all(candidate[i] for i in (0,1,2,4,9,ref_slot,bones_slot)):
     table=candidate;break
   if not table:raise RuntimeError('SteamVR 缺少可用的手骨输入接口（012 / 011 / 010）。')
   def func(idx,*args):return c.CFUNCTYPE(I,*args)(table[idx])
   check(func(0,S)(str(manifest(Path(tmp))).encode()))
   def handle(path,slot=2):
    h=H()
    check(func(slot,S,P)(path.encode(),byref(h)))
    return h.value
   aset=Set(handle('/actions/measure',1))
   root=ROOT
   hands=[handle('/actions/measure/in/'+s+'_hand') for s in ['left','right']]
   active=func(9,H,P,U)
   update=func(4,P,U,U)
   bones=func(bones_slot,H,I,I,P,U)
   tick=0;mode=0;present=0
   sys.stdout.buffer.write(b'FrameCurl-1\n')
   sys.stdout.buffer.flush()
   while True:
    now=time.monotonic()
    if now>=tick:
     tick=now+.12
     try:
      ok,l,r,m=map(int,(root/'thumb.txt').read_text().split())
      status=(root/'curl-status.txt').read_text().split()
      present=int(next((v[6:] for v in status if v.startswith('hands=')),'3'))
      mode=m if ok and 0<=time.time()-(root/'thumb.txt').stat().st_mtime<1.6 else 0
     except (OSError,ValueError):mode=0
    flags=0
    a=(Bone*31)()
    b=(Bone*31)()
    if mode and update(byref(aset),sizeof(aset),1)==0:
     for j,h in enumerate(hands):
      if not present&(1<<j):continue
      status=Active()
      if active(h,byref(status),sizeof(status))==0 and status.active and bones(h,1,1,[a,b][j],31)==0:flags|=1<<j
    sys.stdout.buffer.write(struct.pack('<4sBBH',b'FC01',mode,flags,0)+bytes(a)+bytes(b))
    sys.stdout.buffer.flush()
    time.sleep(.009 if flags else .05)
 except (BrokenPipeError,KeyboardInterrupt):pass
 finally:lib.VR_ShutdownInternal()

if __name__=='__main__':
 try:
  for _ in range(15):
   state=driver() or {}
   if 'hands' in state:break
   time.sleep(.05)
  if state.get('relay')=='direct':
   direct(sys.stdout.buffer,Path('/run/user')/str(os.getuid()))
  else:
   legacy()
 except (BrokenPipeError,KeyboardInterrupt):pass
