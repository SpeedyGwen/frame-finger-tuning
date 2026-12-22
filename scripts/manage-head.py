"""PC management entry point. Only the fixed actions below are exposed over SSH."""
import math, struct, shutil, fcntl, hashlib, io, json, os, platform, re, signal, subprocess as sp, sys, tarfile, tempfile, time
from pathlib import Path

VERSION = '1.1.0'
LEGACY = {
    'ab501a32819b6f5057511cea389fb8a8294b2ee17e1936b2f2380530baccfec6':'0.4.1',
    '433e1685fc2fa8a99d9cf02c73cf3a7ab084933ebbd8c86a5832ef3b1a624ad3':'0.5.0',
    '1ccc71136aca7abe553bce259cfd5a49d3ab0fe0e748de940fdd8b40aa47d55d':'0.5.1',
    '81a855032f51fd0b623ccc602a96f56f4cefec32c937661f1f8939c85a82f39b':'0.5.2',
    'd94701e13da4660d08904a1a57d480049e9247c135f7e8fe43d4792d355ee2e5':'0.5.3',
    '02e98d829a6e7cfe066b7c6cd3d67dcf5466456dc08f04b3d46aaf0041d05f35':'0.5.4',
}
HOME=Path.home()
ROOT=HOME/'.local/share/frame-finger-release'
STATE=ROOT/'state/settings-ui'
DRIVER=ROOT/'frame_finger_correction'
LIB=DRIVER/'bin/linuxarm64/driver_frame_finger_correction.so'
DISABLED=STATE/'pc-disabled.json'

class Problem(Exception):pass

def require(test,code='invalid'):
    if not test: raise Problem(code)

def trace(step,code=0,ms=0,reason='ok'):
    if __name__=='__main__':
        print('FFT1',step,code,ms,reason,file=sys.stderr,flush=True)

def reason_for(stderr):
    lower=(stderr or b'').lower()
    for marker,reason in ((b'permission denied','permission'),(b'no space left','space'),
                          (b'no such file','missing'),(b'read-only','readonly'),
                          (b'driver already','conflict'),(b'legacy driver','conflict'),
                          (b'reference data missing','poses'),(b'openvr','openvr'),
                          (b'timed out','timeout'),(b'busy','busy')):
        if marker in lower:return reason
    return 'failed'

def child_diagnostics(data):
    for line in (data or b'').splitlines()[:100]:
        match=re.fullmatch(rb'FFT1 ([a-z0-9_-]{1,32}) (-?\d{1,4}) (\d{1,6}) ([a-z]{1,16})',line)
        if match:trace(*(x.decode('ascii') for x in match.groups()))

def execute(step,args,timeout,**options):
    start=time.monotonic()
    try:
        result=sp.run(args,capture_output=True,timeout=timeout,**options)
    except sp.TimeoutExpired as exc:
        if step=='reference':child_diagnostics(exc.stderr)
        trace(step,124,timeout*1000,'timeout')
        raise
    except OSError as err:
        trace(step,err.errno or 1,0,'os')
        raise
    if step in ('install','uninstall','reference'):child_diagnostics(result.stderr)
    normal=result.returncode==0 or (step in ('stream','active','enabled') and result.returncode in (1,3))
    trace(step,result.returncode,int((time.monotonic()-start)*1000),'ok' if normal else reason_for(result.stderr))
    return result

def call(*args,timeout=25):
    cmd=Path(args[0]).name
    if cmd=='systemctl':
        step={'is-active':'active','is-enabled':'enabled','restart':'restart',
              'start':'start','enable':'service-enable','disable':'service-disable'}[args[2]]
    elif cmd=='vrpathreg':step=args[1]
    elif cmd=='python3':step='reference' if Path(args[1]).name=='reference.py' else 'uninstall'
    elif cmd=='pgrep':step='stream'
    else:step='install'
    return execute(step,args,timeout)

def digest(p):
    with p.open('rb') as f:return hashlib.file_digest(f,'sha256').hexdigest()

def streaming():
    return call('pgrep','-u',str(os.getuid()),'-x','vrlinkrunthread').returncode==0

def active():return call('systemctl','--user','is-active','--quiet','steamvr.service').returncode==0

def registrations():
    path=HOME/'.config/openvr/openvrpaths.vrpath'
    if not path.exists():return 0
    try:
        entries=json.loads(path.read_text()).get('external_drivers')
        if entries is None:return 0
        require(isinstance(entries,list),'registry')
        return sum(isinstance(d,str) and Path(d)==DRIVER for d in entries)
    except (OSError, ValueError, AttributeError):
        raise Problem('registry')

def check_release():
    for p in [ROOT,STATE,LIB,ROOT/'selection.json',DISABLED]:require(p.resolve()==p)
    if not (ROOT/'selection.json').exists():
        require(not DRIVER.exists() and not registrations(),'incomplete')
        return None,'none'
    rid=json.loads((ROOT/'selection.json').read_text())['current']
    require(re.fullmatch('[a-f0-9]{64}',rid))
    folder=ROOT/'releases'/rid
    require(folder.resolve()==folder)
    files=json.loads((folder/'payload.json').read_text())
    require(hashlib.sha256(json.dumps(files,sort_keys=True).encode()).hexdigest()==rid)
    require(all(Path(n).name==n and not (folder/n).is_symlink() and (folder/n).is_file() and digest(folder/n)==h for n,h in files.items()),'incomplete')
    require(LIB.is_file() and digest(LIB)==files['driver_frame_finger_standalone.so'] and registrations()==1 and (ROOT/'dashboard.vrmanifest').is_file(),'incomplete')
    version=re.search(r"^FRAME_FINGER_VERSION = '([0-9]+\.[0-9]+\.[0-9]+)'$",(folder/'launch-frame-release.py').read_text(),re.M)
    return folder,version[1] if version else LEGACY.get(rid,'unknown')

def panels():
    for proc in Path('/proc').glob('[0-9]*'):
        try:
            if proc.stat().st_uid!=os.getuid():continue
            exe=(proc/'exe').resolve()
            if exe.name=='frame-finger-settings-beta' and exe.parent.parent==ROOT/'releases' and str(STATE/'preferences.txt').encode() in (proc/'cmdline').read_bytes().split(b'\0'):
                yield int(proc.name),exe.parent
        except OSError:continue

def close_panel():
    for pid,_ in panels():
        try:os.kill(pid,signal.SIGTERM)
        except ProcessLookupError:pass
    if STATE.exists():
        require(not (STATE/'session.lock').is_symlink(),'path')
        with (STATE/'session.lock').open('a') as f:
            for _ in range(55):
                try:fcntl.flock(f,fcntl.LOCK_EX|fcntl.LOCK_NB);return
                except BlockingIOError:time.sleep(.1)
            raise Problem('busy')

def save(p,body):
    with tempfile.NamedTemporaryFile(dir=p.parent,delete=False) as f:
        f.write(body);f.flush();os.fsync(f.fileno())
    os.replace(f.name,p)

def loaded(folder):
    heartbeat=STATE/'ui-heartbeat.txt'
    return folder is not None and any(path==folder for _,path in panels()) and heartbeat.exists() and 0<=time.time()-heartbeat.stat().st_mtime<3

def skeleton_ready(status):
    fields=status.split()
    if 'linked=true' not in fields:return False
    if 'refs_ready=false' in fields:
        # Only the new release carries a supervised, restart-free retry worker.
        return (STATE/'reference-pending').is_file()
    if 'refs_ready=true' in fields:return True
    # Enable can target a previously installed driver without the new status field.
    return valid_reference(STATE/'reference.bin')

def restart_and_verify(uninstall):
    started=time.time()
    require(call('systemctl','--user','restart','steamvr.service',timeout=65).returncode==0,'restart')
    folder,_=check_release()
    begin=time.monotonic()
    previous=None
    for _ in range(40):
        stage='wait-steam'
        if active():
            if uninstall and folder is None and not registrations():return
            stage='wait-remove' if uninstall else 'wait-panel'
            if not uninstall and loaded(folder) and (STATE/'ui-heartbeat.txt').stat().st_mtime>=started:
                stage='wait-status'
                status_path=STATE/'curl-status.txt'
                if status_path.is_file() and status_path.stat().st_mtime>=started:
                    status=status_path.read_text()
                    if skeleton_ready(status):
                        trace('startup-ready',0,int((time.monotonic()-begin)*1000))
                        return
                    stage='wait-link' if 'linked=true' not in status.split() else 'wait-refs'
        if stage!=previous:
            trace(stage,0,int((time.monotonic()-begin)*1000))
            previous=stage
        time.sleep(1)
    elapsed=int((time.monotonic()-begin)*1000)
    trace(stage,124,elapsed,'timeout')
    trace('heartbeat',1,elapsed,'failed')
    raise Problem('verify')

def extract(tmp,body,expected):
    require(hashlib.sha256(body).hexdigest()==expected,'archive')
    with tarfile.open(fileobj=io.BytesIO(body)) as archive:
        for m in archive:
            require(m.isfile() and Path(m.name).name==m.name and m.size<32000000,'archive')
            (tmp/m.name).write_bytes(archive.extractfile(m).read())

def supported():
    require(platform.machine()=='aarch64' and os.getuid()!=0 and Path('/opt/steamvr/bin/linuxarm64/vrpathreg').is_file(),'device')

def desktop():
    return HOME/'.local/share/applications/frame-finger-correction.desktop'

def has_install():
    # Both upstream projects use this exact driver, desktop entry and release root.
    return bool(registrations() or desktop().exists() or any((ROOT/n).exists() for n in
        ('selection.json','dashboard.vrmanifest','dashboard-launch','frame_finger_correction','curl-backup.json'))
        or any((ROOT/'releases').glob('[a-f0-9]'*64)))

def valid_reference(path):
    # Same bone, quaternion and index-finger range as Rust get_refs().
    if path.is_symlink() or not path.is_file() or path.stat().st_size!=3968:return False
    bones=list(struct.iter_unpack('<8f',path.read_bytes()))
    if len(bones)!=124:return False
    for b in bones:
        if not all(abs(x)<2 for x in b[:4]) or not .96<=sum(x*x for x in b[4:])<1.04:return False
    for i in (8,70):
        a,b=bones[i][4:],bones[i+31][4:]
        dot=abs(sum(x*y for x,y in zip(a,b)))
        if dot>=math.cos(math.radians(32.5))*math.sqrt(sum(x*x for x in a)*sum(y*y for y in b)):return False
    return True

def valid_profile(data):
    # Match frame-settings-profile.hpp, including older four-finger profiles.
    if len(data)>4096:return False
    try:
        tokens=data.decode('ascii').split()
        if any('_' in token for token in tokens[1:]):return False
        fields=iter(tokens)
        tag=next(fields)
        if not re.fullmatch('FRAME_FINGER_PROFILE_[1-4]',tag) or next(fields) not in ('0','1'):return False
        version=int(tag[-1])
        if version>=3 and not (int(version==3)<=int(next(fields))<2**64):return False
        for row in range(8):
            if (int(next(fields)),int(next(fields)))!=divmod(row,4):return False
            if next(fields) not in ('0','1') or next(fields) not in ('manual','dynamic'):return False
            if not 0<=float(next(fields))<=.9:return False
            if version==4 or (version>=2 and row%4>=2):
                if not .25<=float(next(fields))<=1:return False
        return next(fields,None) is None
    except (StopIteration,ValueError):return False

def valid_mode(raw):
    value=raw.strip()
    return bool(re.fullmatch(rb'(?:0|[1-9][0-9]?)',value) and int(value)<=30 and int(value)&3!=3)

def valid_settings():
    profile=STATE/'preferences.txt'
    mode=STATE/'curl-mode.txt'
    return (mode.is_file() and not mode.is_symlink() and mode.stat().st_size<=16 and valid_mode(mode.read_bytes())
            and (not profile.exists() or (not profile.is_symlink() and profile.stat().st_size<=4096
                                           and valid_profile(profile.read_bytes()))))

def reference_pending():
    if not (STATE/'reference-pending').is_file():return False
    try:
        return 'refs_ready=true' not in (STATE/'curl-status.txt').read_text().split() or not valid_reference(STATE/'reference.bin')
    except OSError:
        return True

def driver_diagnostics():
    # SteamVR logs report successful loads, not proof of interception.
    def safe(name):
        return isinstance(name,str) and re.fullmatch('[A-Za-z0-9][A-Za-z0-9_.-]{0,63}',name)
    hints=set()
    def hint(text):
        compact=re.sub('[^a-z0-9]','',text.lower())
        if 'gunstockbuddy' in compact:hints.add('GunstockBuddy')
        if '00vrinput' in compact:hints.add('00vrinput')
    registered=set()
    loaded=set()
    owners={}
    try:
        config=json.loads((HOME/'.config/openvr/openvrpaths.vrpath').read_text())
        try:
            runtime=Path(config['runtime'][0])
            if runtime.is_absolute():
                for driver in (runtime/'drivers').iterdir():
                    if driver.is_dir():hint(driver.name)
        except (OSError,KeyError,TypeError,IndexError):pass
        for root in (config.get('external_drivers') or [])[:64]:
            try:
                if not isinstance(root,str) or not Path(root).is_absolute():continue
                for part in Path(root).parts[-4:]:hint(part)
                manifest=Path(root)/'driver.vrdrivermanifest'
                if not manifest.is_file() or manifest.stat().st_size>65536:continue
                name=json.loads(manifest.read_text()).get('name')
                if safe(name) and name!='frame_finger_correction':registered.add(name)
            except (OSError,ValueError,AttributeError):continue
        with (Path(config['log'][0])/'vrserver.txt').open('rb') as f:
            # Only scan a bounded log prefix and tail for startup lines.
            data=f.read(1024*1024)
            size=os.fstat(f.fileno()).st_size
            if size>len(data):
                f.seek(max(len(data),size-1024*1024))
                data+=b'\n'+f.read(1024*1024)
        for line in data.decode(errors='replace').splitlines():
            if 'Loaded server driver ' in line:hint(line.split('Loaded server driver ',1)[1])
        loaded=set(re.findall(r'Loaded server driver ([A-Za-z0-9][A-Za-z0-9_.-]{0,63}) \(IServerTrackedDeviceProvider_',data.decode(errors='replace')))
        loaded-=set(('cv','deckard','frame_hmd','frame_controller','frame_finger_correction','htc','prism','oculus','indexcontroller','indexhmd'))
    except (OSError,ValueError,TypeError,IndexError,KeyError,AttributeError):pass
    try:
        source=STATE/'input-owners.txt'
        if source.is_file() and not source.is_symlink() and source.stat().st_size<=512 and -1<=time.time()-source.stat().st_mtime<6:
            pid,*items=source.read_text().splitlines()
            if pid.isdecimal() and (Path('/proc')/pid/'comm').read_text().strip()=='vrserver':
                for item in items:
                    kind,_,name=item.partition(' ')
                    if kind in ('button','scalar','skeleton') and safe(name):owners[kind]=name
    except (ValueError,OSError):pass
    return dict(registered=sorted(registered)[:24],loaded=sorted(loaded)[:24],owners=owners,hints=sorted(hints))

def input_details():
    # Diagnostic only. Never infer a controller collision from silent sensors.
    def recent(name,limit):
        p=STATE/name
        try:
            if p.is_file() and not p.is_symlink() and p.stat().st_size<=4096 and -1<=time.time()-p.stat().st_mtime<limit:
                return p.read_text(encoding='utf8',errors='replace')
        except OSError:pass
        return ''
    stage=recent('compat-status.txt',4).split()
    if len(stage)==4 and stage[0]=='FRAME_COMPAT_STATUS_1':
        states={'waiting':'waiting','structurally_compatible':'ready','observing':'observing',
                'verified':'verified','active':'active','rejected':'rejected','restore_failed':'restore','stopped':'stopped'}
        if stage[2] in states:trace('route-'+states[stage[2]])
    status=recent('curl-status.txt',3)
    if not status:
        trace('caps-stale')
        return
    flags=status.split()
    trace('caps-state',int('linked=true' in flags)+2*int('live=true' in flags)+4*int('refs_ready=true' in flags))
    for side in ('left','right'):
        group=re.search(r'\b'+side+r'_caps=\[([^\]]{0,1500})\]',status)
        if not group:continue
        channels=('trigger','grip','ring','pinky','bumper','thumbrest','thumbstick','system')
        registered=sampled=0
        for name,v in re.findall(r'(?:^| )([a-z]+)=(-?\d+\.\d+)/\d+',group[1]):
            if name not in channels:continue
            bit=1<<channels.index(name)
            registered|=bit
            if 0<=float(v)<=1:sampled|=bit
        trace('caps-'+side,registered,sampled)

def reference_details():
    input_details()
    # Only copy fixed-format records, never terminal output or hand data.
    path=STATE/'reference-status.txt'
    try:
        records=path.read_bytes().splitlines()[:64] if path.is_file() and not path.is_symlink() and path.stat().st_size<=4096 else []
    except OSError:
        records=[]
    if records:
        try:trace('ref-age',min(999999,max(0,int(time.time()-path.stat().st_mtime))))
        except OSError:pass
        for line in records:
            match=re.fullmatch(rb'FFT1 (ref-[a-z0-9-]{1,26}) (-?\d{1,6}) (\d{1,6}) (ok|invalid|openvr|poses|timeout|os)',line)
            if match:trace(*(v.decode('ascii') for v in match.groups()))
    try:
        flags=(STATE/'curl-status.txt').read_text().split()
        for flag in flags:
            if re.fullmatch(r'smoothing=(?:[0-9]{1,2}|100)',flag):trace('smoothing',int(flag.split('=')[1]))
        for token in flags:
            match=re.fullmatch(r'auto_native_L_R=(-1|[0-9]|1[0-5]),(-1|[0-9]|1[0-5])',token)
            if match:
                for side,mask in zip(('left','right'),match.groups()):
                    if mask!='-1':trace('auto-'+side,int(mask))
        if 'native4=true' in flags:trace('input-native')
        elif 'native4=false' in flags:trace('input-caps')
    except OSError:pass
    pending=reference_pending()
    if pending:
        if valid_reference(STATE/'reference.bin'):trace('ref-wait-ack')
        trace('ref-pending')
    elif valid_reference(STATE/'reference.bin'):trace('ref-cached')
    return pending

def current_install(rid):
    # Failure here is a repair request, never a reason to reject an upgrade.
    try:
        if not rid or DISABLED.exists() or (STATE/'pending-restart').exists():return False
        selected=json.loads((ROOT/'selection.json').read_text())['current']
        if selected!=rid:return False
        folder,version=check_release()
        ref=STATE/'reference.bin'
        descriptor=json.loads((DRIVER/'driver.vrdrivermanifest').read_text())
        manifest=json.loads((ROOT/'dashboard.vrmanifest').read_text())
        app=manifest['applications'][0]
        launcher=ROOT/'dashboard-launch'
        return bool(folder and version==VERSION and (valid_reference(ref) or (
                        not ref.exists() and (STATE/'reference-pending').is_file() and 'reference.py' in json.loads((folder/'payload.json').read_text()))) and valid_settings()
                    and launcher.is_file() and not launcher.is_symlink() and os.access(launcher,os.X_OK)
                    and 'launch-frame-release.py' in launcher.read_text()
                    and app['app_key']=='frame.finger.correction.release'
                    and app['binary_path_linux_arm']==str(ROOT/'dashboard-launch')
                    and desktop().is_file() and '# Frame Finger Correction release launcher' in desktop().read_text().splitlines()
                    and descriptor.get('name')=='frame_finger_correction'
                    and descriptor.get('alwaysActivate') is True and (STATE/'curl-mode.txt').is_file())
    except (Problem,OSError,ValueError,KeyError,IndexError,TypeError,AttributeError,RuntimeError):
        return False

def peer_ready(meta):
    base=HOME/'.local/share/framecurl-auto'
    unit=HOME/'.config/systemd/user/framecurl-auto.service'
    ident=meta.get('id','')
    if not re.fullmatch('[a-f0-9]{32}',ident):return False
    try:
        path=base/'pairs'/ident
        return (path.is_file() and not path.is_symlink() and path.stat().st_size==32
                and (base/'leaf.pem').is_file() and (base/'leaf.key').is_file()
                and (base/'port').read_text().strip()==str(meta.get('port'))
                and digest(base/'auto-host.py')==meta.get('host')
                and digest(base/'send-hand.py')==meta.get('sender')
                and '# FrameCurlAuto v1' in unit.read_text()
                and call('systemctl','--user','is-enabled','--quiet',unit.name).returncode==0)
    except (OSError,ValueError):return False

def inspect(action):
    present=has_install()
    info=dict(stream=streaming(),present=present)
    if action=='inspect':
        meta=json.loads(sys.stdin.buffer.read(2048))
        info.update(current=current_install(meta.get('release')),paired=peer_ready(meta))
        trace('current' if info['current'] else ('legacy' if present else 'fresh'))
        trace('paired' if info['paired'] else 'unpaired')
        if info['current']:
            info['running']=loaded(ROOT/'releases'/meta['release'])
            info['version']=VERSION
            info['refs_pending']=reference_details()
        return info
    try:
        folder,version=check_release()
        if present and not folder:raise Problem('incomplete')
        if folder and version==VERSION and not DISABLED.exists() and not current_install(folder.name):
            return dict(info,version=version,repair=True)
    except (Problem,OSError,ValueError,KeyError,TypeError,AttributeError,RuntimeError):
        return dict(info,version='unknown',repair=True)
    return dict(info,version=version,disabled=DISABLED.exists(),running=loaded(folder),steam=active(),refs_pending=reference_details() if folder else False)

def dashboard(tmp,action):
    # Never run code from an old or incomplete installation.
    helper=tmp/'frame-release-dashboard'
    helper.chmod(0o700)
    result=execute('dashboard-'+action,[helper,action,ROOT/'dashboard.vrmanifest'],16,
                   env=dict(os.environ,LD_LIBRARY_PATH='/opt/steamvr/bin/linuxarm64'))
    require(result.returncode==0,'cleanup' if action=='unregister' else 'dashboard')

def owned_paths():
    # No paths from selection.json, a manifest, or OpenVR are used for deletion.
    paths=[DRIVER, ROOT/'selection.json',ROOT/'dashboard.vrmanifest',ROOT/'dashboard-launch',
           ROOT/'curl-backup.json',ROOT/'visual-assets',STATE,ROOT/'state/scalar-audit',desktop()]
    for p in [ROOT,ROOT/'releases',LIB,STATE/'reference.bin',ROOT/'stage.lock',*paths]:
        require(not p.is_symlink() and p.resolve()==p,'path')
    if desktop().exists():
        require('# Frame Finger Correction release launcher' in desktop().read_text().splitlines(),'path')
    descriptor=DRIVER/'driver.vrdrivermanifest'
    require(not descriptor.is_symlink(),'path')
    if descriptor.is_file():
        try:name=json.loads(descriptor.read_text()).get('name')
        except (ValueError,AttributeError):name=None
        require(name in (None,'frame_finger_correction'),'path')
    for p in (ROOT/'releases').glob('[a-f0-9]'*64):
        require(not p.is_symlink() and p.is_dir(),'path')
        if any((p/n).exists() for n in ('payload.json','launch-frame-release.py','frame-finger-settings-beta','driver_frame_finger_standalone.so')) or not any(p.iterdir()):
            paths.append(p)
    return [p for p in paths if p.exists()]

def unregister():
    count=registrations()
    while count:
        call('/opt/steamvr/bin/linuxarm64/vrpathreg','removedriver',str(DRIVER),timeout=15)
        remaining=registrations()
        require(remaining<count,'registry')
        count=remaining

PROJECT = 'WhitefoxQAQ/frame-finger-tuning'
CALIBRATION = ('preferences.txt','language.txt','dynamic-baselines.txt','thumb-space.txt',
               'thumb-calibration.txt','finger-separation.txt','smoothing.txt','spread.txt','spread-deadzone.txt','spread-mode.txt')
RECEIPT = 'calibration-owner.json'

def calibration_hashes():
    return {n:digest(STATE/n) for n in (*CALIBRATION,'curl-mode.txt','reference.bin')
            if not (STATE/n).is_symlink() and (STATE/n).is_file() and (STATE/n).stat().st_size<=65536}

def settings_origin():
    # A selected upstream release takes precedence over stray files.
    try:
        selection=ROOT/'selection.json'
        if selection.is_file():
            try:rid=json.loads(selection.read_bytes())['current']
            except (ValueError,KeyError,TypeError):rid=None
            if isinstance(rid,str) and re.fullmatch('[a-f0-9]{64}',rid):
                if rid in LEGACY:return 'project'
                launcher=ROOT/'releases'/rid/'launch-frame-release.py'
                if launcher.is_file() and not launcher.is_symlink():
                    lines=launcher.read_text().splitlines()
                    return 'project' if f"FRAME_FINGER_PROJECT = '{PROJECT}'" in lines else 'upstream'
        if LIB.is_file() and LIB.stat().st_size<=32000000:
            binary=LIB.read_bytes()
            if all(n in binary for n in (b'curl-mode.txt',b'curl-status.txt',b'reference.bin')):return 'project'
            if binary.startswith(b'\x7fELF') and b'frame-finger-release' in binary:return 'upstream'
        receipt=STATE/RECEIPT
        if not has_install() and receipt.is_file() and not receipt.is_symlink():
            data=json.loads(receipt.read_bytes())
            if data.get('project')==PROJECT and isinstance(data.get('files'),dict):return 'receipt'
    except (OSError,ValueError,TypeError,AttributeError):
        pass
    return 'unknown'

def settings_plan():
    origin=settings_origin()
    available=calibration_hashes()
    if origin=='receipt':
        saved=json.loads((STATE/RECEIPT).read_bytes())['files']
        keep={n for n,h in available.items() if saved.get(n)==h}
    elif origin=='project':
        keep=set(available)
    else:
        keep=set()
    if 'preferences.txt' in keep and not valid_profile((STATE/'preferences.txt').read_bytes()):
        keep.remove('preferences.txt')
        trace('profile-reset')
    if 'spread-mode.txt' in keep and (STATE/'spread-mode.txt').read_bytes().strip() not in (b'0',b'1',b'2'):
        keep.remove('spread-mode.txt')
    if 'spread-deadzone.txt' in keep and (STATE/'spread-deadzone.txt').read_bytes().strip() not in (b'0', b'1'):
        keep.remove('spread-deadzone.txt')
    for key in ('smoothing.txt','spread.txt'):
        if key in keep and not re.fullmatch(rb'(?:[0-9]{1,2}|100)',(STATE/key).read_bytes().strip()):
            keep.remove(key)
    if 'curl-mode.txt' in keep and not valid_mode((STATE/'curl-mode.txt').read_bytes()):
        keep.remove('curl-mode.txt')
    if 'reference.bin' in keep and not valid_reference(STATE/'reference.bin'):
        keep.remove('reference.bin')
    # Keep uncertain or broken user data out of the active settings directory.
    quarantine=set()
    if origin!='upstream':
        for n in CALIBRATION:
            path=STATE/n
            if n not in keep and path.is_file() and not path.is_symlink():quarantine.add(n)
    return keep,quarantine

def quarantine_settings(old,names):
    if not old or not names:return
    recovery=Path(tempfile.mkdtemp(prefix='frame-finger-recovery-',dir=ROOT.parent))
    for n in names:
        source=old/n
        if source.is_file() and not source.is_symlink():shutil.copyfile(source,recovery/n)
    trace('quarantine')

def prepare(tmp,keep):
    # Check the new release. Pose acquisition is best effort and may be deferred.
    files=json.loads((tmp/'payload.json').read_text())
    require({'reference.py','frame-release-dashboard','stage-frame-release.py','driver_frame_finger_standalone.so',
             'launch-frame-release.py','frame-finger-settings-beta'} <= files.keys(),'archive')
    for name,h in files.items():
        p=tmp/name
        require(Path(name).name==name and not p.is_symlink() and p.is_file() and digest(p)==h,'archive')
    rid=hashlib.sha256(json.dumps(files,sort_keys=True).encode()).hexdigest()
    ref=STATE/'reference.bin'
    if keep and valid_reference(ref):
        trace('reuse')
        return rid,ref.read_bytes()
    trace('ref-invalid' if ref.exists() else 'ref-missing')
    with tempfile.TemporaryDirectory() as folder:
        target=Path(folder)/'reference.bin'
        try:
            result=call('python3',str(tmp/'reference.py'),str(target),timeout=6)
            if result.returncode==0 and valid_reference(target):
                return rid,target.read_bytes()
            if result.returncode==0:trace('ref-validate',-1,0,'invalid')
        except (sp.TimeoutExpired,OSError):
            pass
    trace('ref-deferred')
    return rid,None

def restore_settings(old,reference,allowed):
    STATE.mkdir(parents=True,exist_ok=True)
    if reference is not None:save(STATE/'reference.bin',reference)
    # Only carry personal calibration from this continuous-curl fork. Discard
    # legacy correction caches, executable files, logs and disabled flags.
    mode=b'13\n'
    if old:
        for n in CALIBRATION:
            if n not in allowed:continue
            p=old/n
            if not p.is_symlink() and p.is_file() and p.stat().st_size<=65536:save(STATE/n,p.read_bytes())
        p=old/'curl-mode.txt'
        if 'curl-mode.txt' in allowed and not p.is_symlink() and p.is_file() and p.stat().st_size<=16:
            try:
                raw=p.read_bytes()
                value=int(raw)
                disabled=old/'pc-disabled.json'
                if disabled.is_file() and not disabled.is_symlink() and disabled.stat().st_size<=1024:
                    value=json.loads(disabled.read_bytes())['mode']
                    raw=f'{value}\n'.encode()
                if type(value) is int and 0<=value<=30 and value&3!=3:mode=raw
            except (KeyError,TypeError,ValueError):pass
    save(STATE/'curl-mode.txt',mode)


def sync_service():
    unit=HOME/'.config/systemd/user/framecurl-auto.service'
    if unit.is_file() and not unit.is_symlink() and '# FrameCurlAuto v1' in unit.read_text():
        return unit.name

def clean_install(tmp,permit,remove=False,verify=False):
    require(ROOT.resolve()==ROOT,'path')
    ROOT.parent.mkdir(parents=True,exist_ok=True)
    lock=ROOT.parent/'.frame-finger-one-click.lock'
    require(not lock.is_symlink(),'path')
    with lock.open('a') as f:
        try:fcntl.flock(f,fcntl.LOCK_EX|fcntl.LOCK_NB)
        except BlockingIOError:raise Problem('busy')
        paths=owned_paths()
        trace('paths')
        keep,uncertain=settings_plan()
        rid=None
        if not remove:
            manifest=json.loads((tmp/'payload.json').read_text())
            if current_install(hashlib.sha256(json.dumps(manifest,sort_keys=True).encode()).hexdigest()):return False
            rid,reference=prepare(tmp,'reference.bin' in keep)
        require(permit or not streaming(),'stream')
        registered=registrations()
        had_dashboard=(ROOT/'dashboard.vrmanifest').exists()
        close_panel()
        trace('close')
        backup=Path(tempfile.mkdtemp(prefix='.frame-finger-migration-',dir=ROOT.parent))
        moved={}
        staging=False
        rebooting=False
        unit=sync_service() if verify else None
        was_enabled=bool(unit and call('systemctl','--user','is-enabled','--quiet',unit).returncode==0)
        try:
            save(backup/'paths.json',json.dumps({str(i):str(p.relative_to(HOME)) for i,p in enumerate(paths)}).encode())
            if had_dashboard:dashboard(tmp,'unregister')
            if registered:unregister()
            for i,path in enumerate(paths):
                dest=backup/str(i)
                path.rename(dest)
                moved[path]=dest
            trace('backup')
            if remove:
                if keep and STATE in moved:
                    old=moved[STATE]
                    restore_settings(old,None,keep)
                    if 'reference.bin' in keep:save(STATE/'reference.bin',(old/'reference.bin').read_bytes())
                    save(STATE/RECEIPT,json.dumps(dict(project=PROJECT,files=calibration_hashes())).encode())
                trace('keep-settings' if keep else 'purge-settings')
            else:
                staging=True
                restore_settings(moved.get(STATE) if keep else None,reference,keep)
                save(STATE/'curl-fresh-install',b'')
                if reference is None:save(STATE/'reference-pending',b'1')
                trace('keep-settings' if keep else 'reset-settings')
                trace('settings')
                result=call('sh',str(tmp/'install.sh'),'--dashboard','--driver',timeout=100)
                require(result.returncode==0,'install')
                selected,version=check_release()
                require(selected and selected.name==rid,'install')
                dashboard(tmp,'enable')
            if verify:
                if not remove:save(STATE/'pending-restart',b'1')
                if unit:
                    if remove:require(call('systemctl','--user','disable','--now',unit).returncode==0,'remove')
                    else:require(call('systemctl','--user','enable',unit).returncode==0,'start')
                rebooting=True
                restart_and_verify(remove)
                (STATE/'pending-restart').unlink(missing_ok=True)
                trace('heartbeat')
            quarantine_settings(moved.get(STATE),uncertain)
        except Exception:
            trace('rollback')
            # Restore the original paths, never launch a legacy uninstaller.
            try:
                if staging:
                    if rebooting:close_panel()
                    if (ROOT/'dashboard.vrmanifest').exists() and (not rebooting or active()):dashboard(tmp,'unregister')
                    unregister()
                    for i,path in enumerate(owned_paths()):
                        if path in moved or path in (DRIVER,ROOT/'selection.json',ROOT/'dashboard.vrmanifest',
                                 ROOT/'dashboard-launch',ROOT/'visual-assets',STATE,ROOT/'state/scalar-audit',
                                 desktop(),ROOT/'releases'/rid):
                            path.rename(backup/f'new-{i}')
                if remove and STATE in moved and STATE.exists():
                    STATE.rename(backup/'new-state')
                for path,saved in moved.items():saved.rename(path)
                if registered and not registrations():
                    require(call('/opt/steamvr/bin/linuxarm64/vrpathreg','adddriver',str(DRIVER)).returncode==0,'restore')
                if unit:
                    require(call('systemctl','--user','enable' if was_enabled else 'disable',unit).returncode==0,'restore')
                if had_dashboard and active() and not rebooting:dashboard(tmp,'enable')
                if rebooting:
                    require(call('systemctl','--user','restart','steamvr.service',timeout=65).returncode==0,'restore')
                    if had_dashboard:dashboard(tmp,'enable')
            except Exception as error:
                raise Problem('restore') from error
            shutil.rmtree(backup)
            trace("restored")
            raise
        shutil.rmtree(backup)
        trace('cleaned')
        return bool(keep) if remove else True

def manage(action,permit,expected):
    supported()
    if action in ('query','inspect'):return inspect(action)
    require(action in ('install','disable','enable','uninstall'))
    kept=None
    if action=='uninstall' and not has_install():
        if settings_origin()=='receipt' or not any((STATE/n).is_file() for n in CALIBRATION):
            return dict(version='none')
    if action in ('disable','enable'):
        folder,version=check_release()
        if action=='disable' and not folder:return dict(version='none')
        if action=='enable' and not folder:raise Problem('absent')
    if action=='disable':
        require(permit or not streaming(),'stream')
        previous=(STATE/'curl-mode.txt').read_bytes()
        require(valid_mode(previous))
        close_panel()
        if not DISABLED.exists():
            save(DISABLED,json.dumps({'mode':int(previous)}).encode())
            try:save(STATE/'curl-mode.txt',b'0\n')
            except Exception:
                DISABLED.unlink(missing_ok=True)
                raise
        return dict(version=version,disabled=True)
    body=sys.stdin.buffer.read(16000000)
    require(hashlib.sha256(body).hexdigest()==expected,'archive')
    require(permit or not streaming(),'stream')
    if not active():
        require(call('systemctl','--user','start','steamvr.service',timeout=55).returncode==0,'start')
        time.sleep(3)
    with tempfile.TemporaryDirectory(prefix='FrameSetup-') as tmp:
        tmp=Path(tmp);extract(tmp,body,expected)
        trace('archive')
        if action=='uninstall':
            kept=clean_install(tmp,permit,remove=True,verify=True)
        elif action=='install':
            if not clean_install(tmp,permit,verify=True):return dict(version=VERSION,unchanged=True,refs_pending=reference_details())
        else:
            pending=STATE/'pending-restart'
            if not DISABLED.exists() and loaded(folder) and not pending.exists():return dict(version=version,unchanged=True,refs_pending=reference_details())
            disabled=DISABLED.read_bytes() if DISABLED.exists() else None
            previous=(STATE/'curl-mode.txt').read_bytes()
            save(pending,b'1')
            try:
                if disabled is not None:
                    mode=json.loads(disabled)['mode']
                    require(type(mode) is int and 0<=mode<=30 and mode&3!=3)
                    save(STATE/'curl-mode.txt',f'{mode}\n'.encode())
                    DISABLED.unlink()
                dashboard(tmp,'enable')
                unit=sync_service()
                if unit:require(call('systemctl','--user','enable',unit).returncode==0,'start')
                restart_and_verify(False)
                pending.unlink(missing_ok=True)
                trace('heartbeat')
            except Exception:
                if disabled is not None:
                    save(DISABLED,disabled)
                    save(STATE/'curl-mode.txt',previous)
                    close_panel()
                raise
        return dict(version=check_release()[1],restarted=True,kept=kept,refs_pending=reference_details() if action!='uninstall' else False)

def main():
    os.umask(0o077)
    if sys.argv[1:]==['local-remove']:
        supported()
        if has_install():clean_install(Path(__file__).resolve().parent,False,remove=True)
        return
    if sys.argv[1:] in (['local-install'],['local-restart']):
        supported()
        if not clean_install(Path(__file__).resolve().parent,False,verify=sys.argv[1]=='local-restart'):
            print('已是当前版本，跳过安装。')
            sys.exit(10)
        if reference_details():print('参考姿态暂不可用。先使用原生手骨，调校应用运行时将自动重试。')
        return
    action=None
    try:
        action,allow,digest_arg=sys.argv[1:]
        reply=manage(action,allow=='confirmed',digest_arg)
    except Problem as err:
        trace('manager',1,0,str(err))
        reply={'error':str(err)}
    except sp.TimeoutExpired:reply={'error':'timeout'}
    except Exception as err:
        trace('manager',getattr(err,'errno',None) or 1,0,'os' if isinstance(err,OSError) else 'invalid')
        reply={'error':'invalid'}
    if action in ('query','inspect','install'):
        try:reply['drivers']=driver_diagnostics()
        except Exception:pass
    print(json.dumps(reply,separators=(',',':')))
if __name__=='__main__':main()
