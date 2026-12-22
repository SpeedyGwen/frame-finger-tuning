"""Offline lifecycle tests. SteamVR and controller hardware are mocked.
Run on Linux with: python3 scripts/test-manage-head.py path/to/FrameFingerTuning-ARM64.tar.gz
"""
from pathlib import Path
import struct, sys, os, json, hashlib, tempfile, subprocess, importlib.util, io, types, unittest
from unittest.mock import patch

def module(name,path):
    spec=importlib.util.spec_from_file_location(name,path)
    mod=importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod

# Windows builds can exercise staging and migration with a stubbed POSIX lock.
if sys.platform=='win32':
    sys.modules.setdefault('fcntl',types.SimpleNamespace(LOCK_NB=1,LOCK_EX=2,flock=lambda *args:None))
m=module('manage',Path(__file__).with_name('manage-head.py'))
package=Path(sys.argv.pop(1)).read_bytes();checksum=hashlib.sha256(package).hexdigest()
PROFILE='FRAME_FINGER_PROFILE_4 1 0\n'+''.join(f'{i//4} {i%4} 1 dynamic 0.1 0.9\n' for i in range(8))
def poses():
    return b''.join(struct.pack('<8f',0,0,0,1,*((0,1,0,0) if i in (39,101) else (1,0,0,0))) for i in range(124))

class Lifecycle(unittest.TestCase):
    def setUp(self):
        temp=tempfile.TemporaryDirectory();self.addCleanup(temp.cleanup)
        self.home=Path(temp.name).resolve();root=self.home/'.local/share/frame-finger-release';state=root/'state/settings-ui';driver=root/'frame_finger_correction'
        self.active=True;self.open=False;self.stream=False;self.restarts=0;self.installs=0;self.ref_error=False
        self.registry=self.home/'.config/openvr/openvrpaths.vrpath'
        self.registry.parent.mkdir(parents=True)
        self.registry.write_text(json.dumps({'external_drivers':None}))
        self.fail_install=False
        self.events=[]
        patches=dict(HOME=self.home,ROOT=root,STATE=state,DRIVER=driver,LIB=driver/'bin/linuxarm64/driver_frame_finger_correction.so',DISABLED=state/'pc-disabled.json',supported=lambda:None,active=lambda:self.active,streaming=lambda:self.stream,loaded=lambda f:self.open,panels=lambda:[],call=self.command)
        for k,v in patches.items():
            obj=patch.object(m,k,v);obj.start();self.addCleanup(obj.stop)
        for obj in [patch.object(m.sp,'run',side_effect=self.helper),patch.object(m.time,'sleep',return_value=None)]:obj.start();self.addCleanup(obj.stop)
    def drivers(self):
        return json.loads(self.registry.read_text())['external_drivers'] or []
    def register(self,drivers):
        self.registry.write_text(json.dumps({'external_drivers':drivers}))
    def helper(self,args,**kwargs):
        code=0
        name=Path(args[0]).name
        if name=='vrpathreg':
            drivers=self.drivers()
            if args[1]=='finddriver':
                code=0 if any(Path(p).name==args[2] for p in drivers) else 1
            elif args[1]=='removedriver':
                self.assertEqual(Path(args[2]),m.DRIVER)
                drivers.remove(str(m.DRIVER))
                self.register(drivers)
            elif args[1]=='adddriver':
                self.assertTrue(m.LIB.is_file())
                self.register(drivers+[str(args[2])])
            else:raise AssertionError(args)
            self.events.append(args[1])
        elif name=='frame-release-dashboard':
            self.assertEqual(Path(args[2]),m.ROOT/'dashboard.vrmanifest')
            self.events.append(args[1])
        elif name!='desktop-file-validate':raise AssertionError(args)
        return subprocess.CompletedProcess(args,code)
    def stage(self,path,argv):
        stage=module('stage',path)
        with patch.object(sys,'argv',[str(path),*argv]),patch.object(Path,'home',return_value=self.home), \
             patch.object(os,'getuid',return_value=1000,create=True),patch.object(stage.platform,'system',return_value='Linux'), \
             patch.object(stage.platform,'machine',return_value='aarch64'),patch('builtins.print'):
            stage.main()
    def command(self,*args,**kwargs):
        if args[0]=='sh':
            self.installs+=1
            self.assertEqual(Path(args[1]).name,'install.sh')
            self.assertFalse(m.DRIVER.exists())
            self.assertFalse(m.registrations())
            self.assertFalse((m.ROOT/'selection.json').exists())
            self.assertFalse(m.desktop().exists())
            self.stage(Path(args[1]).with_name('stage-frame-release.py'),['stage',*args[2:]])
            self.open=False
            if self.fail_install:return subprocess.CompletedProcess(args,1)
        elif args[0]=='python3' and Path(args[1]).name=='reference.py':
            self.events.append('capture')
            if self.ref_error=='timeout':raise subprocess.TimeoutExpired(args,6)
            if self.ref_error=='invalid':
                Path(args[2]).write_bytes(bytes(3968))
                return subprocess.CompletedProcess(args,0)
            if self.ref_error:return subprocess.CompletedProcess(args,1)
            Path(args[2]).write_bytes(poses())
        elif args[0]=='python3':
            self.assertEqual(args[2],'uninstall')
            self.stage(Path(args[1]),['uninstall'])
            self.open=False
        elif Path(args[0]).name=='vrpathreg':return self.helper(args)
        elif args[:3]==('systemctl','--user','restart'):
            self.restarts+=1;self.open=m.LIB.is_file()
            if not self.open:return subprocess.CompletedProcess(args,0)
            (m.STATE/'curl-status.txt').write_text('linked=true refs_ready='+str(m.valid_reference(m.STATE/'reference.bin')).lower());(m.STATE/'ui-heartbeat.txt').touch()
            for n in ['curl-status.txt','ui-heartbeat.txt']:os.utime(m.STATE/n,(m.time.time()+.1,m.time.time()+.1))
        elif args[:3]==('systemctl','--user','start'):self.active=True
        else:raise AssertionError(args)
        return subprocess.CompletedProcess(args,0)
    def run_action(self,op,approved=False,h=checksum):
        body=package
        if op=='inspect':
            import tarfile
            with tarfile.open(fileobj=io.BytesIO(package)) as tar:
                rid=hashlib.sha256(tar.extractfile('payload.json').read()).hexdigest()
            body=json.dumps(dict(release=rid)).encode()
        with patch.object(sys,'stdin',types.SimpleNamespace(buffer=io.BytesIO(body))):return m.manage(op,approved,h)
    def test_lifecycle(self):
        self.assertEqual(self.run_action('query')['version'],'none');self.active=False
        self.assertEqual(self.run_action('install')['version'],m.VERSION);self.assertTrue(self.active)
        (m.STATE/'preferences.txt').write_text(PROFILE)
        self.assertTrue(self.run_action('inspect')['current'])
        self.assertTrue(self.run_action('install')['unchanged']);self.assertEqual((self.installs,self.restarts),(1,1))
        self.run_action('disable');self.run_action('disable');self.assertEqual((m.STATE/'curl-mode.txt').read_text().strip(),'0')
        self.run_action('enable');self.assertEqual((m.STATE/'curl-mode.txt').read_text().strip(),'13');self.assertFalse(m.DISABLED.exists())
        self.assertEqual(self.run_action('uninstall')['version'],'none');self.assertEqual(self.restarts,3);self.assertEqual((m.STATE/'preferences.txt').read_text(),PROFILE);self.assertEqual(self.run_action('uninstall')['version'],'none')
    def test_stream_guard(self):
        self.stream=True
        with self.assertRaisesRegex(m.Problem,'stream'):self.run_action('install')
        self.assertFalse(self.installs);self.run_action('install',True)
        with self.assertRaisesRegex(m.Problem,'stream'):self.run_action('uninstall')
        with self.assertRaisesRegex(m.Problem,'stream'):self.run_action('disable')
        self.assertTrue(m.LIB.exists());self.assertFalse(m.DISABLED.exists());self.run_action('uninstall',True)
    def test_bad_data(self):
        with self.assertRaisesRegex(m.Problem,'archive'):self.run_action('install',h='0'*64)
        self.assertEqual(self.restarts,0);self.run_action('install');m.LIB.write_bytes(b'invalid')
        self.assertTrue(self.run_action('query')['repair'])
        self.assertFalse(self.run_action('inspect')['current'])
        self.assertTrue(self.run_action('inspect')['present'])
        self.assertEqual(self.run_action('install')['version'],m.VERSION)
    def test_legacy_shared_layout(self):
        for app in ('Frame Finger Correction','Frame Finger Tuning'):
            with self.subTest(app=app):
                self.legacy(app)
                self.assertTrue(self.run_action('inspect')['present'])
                self.assertTrue(self.run_action('query')['repair'])
                self.events.clear()
                self.assertEqual(self.run_action('install')['version'],m.VERSION)
                self.assertEqual([e for e in self.events if e!='capture'][:3],['unregister','removedriver','removedriver'])
                self.assertEqual(self.drivers(),['/unrelated',str(m.DRIVER)])
                self.assertFalse((m.STATE/'old.log').exists())
                self.assertFalse((m.STATE/'preferences.txt').exists())
                self.assertFalse((m.ROOT/'releases'/('a'*64)).exists())
                self.assertTrue((m.ROOT/'keep.txt').is_file())
                self.assertEqual((m.STATE/'curl-mode.txt').read_text().strip(),'13')
                self.run_action('uninstall')
    def legacy(self,app):
        old=m.ROOT/'releases'/('a'*64)
        old.mkdir(parents=True)
        (old/'payload.json').write_text('{bad')
        (m.ROOT/'selection.json').write_text('truncated')
        (m.ROOT/'keep.txt').write_text('unrelated')
        (m.ROOT/'dashboard.vrmanifest').write_text('{}')
        m.desktop().parent.mkdir(parents=True,exist_ok=True)
        m.desktop().write_text('# Frame Finger Correction release launcher\nName='+app)
        m.LIB.parent.mkdir(parents=True)
        m.LIB.write_bytes(b'old')
        m.STATE.mkdir(parents=True,exist_ok=True)
        (m.STATE/'curl-mode.txt').unlink(missing_ok=True)
        (m.STATE/'preferences.txt').write_text('legacy')
        (m.STATE/'old.log').touch()
        self.register(['/unrelated',str(m.DRIVER),str(m.DRIVER)])
    def test_mixed_legacy_folders_never_import_stale_curl_files(self):
        for app in ('Frame Finger Correction','Frame Finger Tuning'):
            with self.subTest(app=app):
                self.legacy(app)
                for n in m.CALIBRATION:(m.STATE/n).write_text('old')
                (m.STATE/'reference.bin').write_bytes(b'x'*3968)
                (m.STATE/'curl-mode.txt').write_text('5')
                self.run_action('install')
                self.assertFalse(any((m.STATE/n).exists() for n in m.CALIBRATION))
                self.assertEqual((m.STATE/'reference.bin').read_bytes(),poses())
                self.assertEqual((m.STATE/'curl-mode.txt').read_text().strip(),'13')
                self.run_action('uninstall')
    def test_direct_legacy_removal(self):
        for app in ('Frame Finger Correction','Frame Finger Tuning'):
            with self.subTest(app=app):
                self.legacy(app)
                (m.STATE/'thumb-calibration.txt').write_text('leftover')
                self.assertFalse(self.run_action('uninstall')['kept'])
                self.assertFalse(m.STATE.exists())
                self.assertFalse(m.DRIVER.exists())
                self.assertFalse(m.desktop().exists())
                self.assertEqual(self.drivers(),['/unrelated'])
                self.assertTrue((m.ROOT/'keep.txt').exists())
    def test_project_upgrade_and_reinstall(self):
        self.run_action('install')
        for n in m.CALIBRATION:(m.STATE/n).write_text(PROFILE if n=='preferences.txt' else '40' if n in ('smoothing.txt','spread.txt') else '2' if n=='spread-mode.txt' else '1' if n=='spread-deadzone.txt' else 'saved-'+n)
        (m.STATE/'curl-mode.txt').write_text('5')
        expected=m.calibration_hashes()
        # Simulate a 0.5.3 selection with a missing release folder.
        (m.ROOT/'selection.json').write_text(json.dumps(dict(current=next(k for k,v in m.LEGACY.items() if v=='0.5.3'))))
        self.run_action('install')
        self.assertEqual(m.calibration_hashes(),expected)
        self.assertTrue(self.run_action('uninstall')['kept'])
        self.assertEqual(m.calibration_hashes(),expected)
        self.run_action('install')
        self.assertEqual(m.calibration_hashes(),expected)
    def test_changed_after_uninstall_expires_receipt(self):
        self.run_action('install')
        (m.STATE/'preferences.txt').write_text(PROFILE)
        self.run_action('uninstall')
        (m.STATE/'preferences.txt').write_text('foreign')
        self.run_action('install')
        self.assertFalse((m.STATE/'preferences.txt').exists())
    def test_selected_upstream_overrides_old_project_files(self):
        self.run_action('install')
        (m.STATE/'preferences.txt').write_text('mixed')
        rid='a'*64
        old=m.ROOT/'releases'/rid
        old.mkdir()
        (old/'launch-frame-release.py').write_text('# upstream')
        (m.ROOT/'selection.json').write_text(json.dumps(dict(current=rid)))
        self.run_action('install')
        self.assertFalse((m.STATE/'preferences.txt').exists())
    def test_orphan_registration(self):
        self.register(['/unrelated',str(m.DRIVER)])
        self.assertTrue(self.run_action('inspect')['present'])
        self.assertEqual(self.run_action('install')['version'],m.VERSION)
        self.assertEqual(self.drivers(),['/unrelated',str(m.DRIVER)])
    def test_no_version_precheck(self):
        self.run_action('install')
        (m.ROOT/'selection.json').unlink()
        with patch.object(m,'check_release',side_effect=AssertionError):
            self.assertTrue(self.run_action('inspect')['present'])
        with patch.object(m,'VERSION','0.0.1'):
            self.assertTrue(self.run_action('install')['restarted'])
    def test_failed_replacement_restores_old_files(self):
        self.legacy('Frame Finger Correction')
        self.fail_install=True
        with self.assertRaisesRegex(m.Problem,'install'):self.run_action('install')
        self.assertEqual(m.LIB.read_bytes(),b'old')
        self.assertEqual((m.ROOT/'selection.json').read_text(),'truncated')
        self.assertEqual((m.STATE/'preferences.txt').read_text(),'legacy')
        self.assertEqual(self.drivers(),['/unrelated',str(m.DRIVER)])
        self.assertEqual(self.restarts,0)
    def test_cache_preferred_over_openvr(self):
        self.run_action('install')
        self.ref_error=True
        self.events.clear()
        (m.ROOT/'dashboard-launch').unlink()
        result=self.run_action('install')
        self.assertFalse(result['refs_pending'])
        self.assertNotIn('capture',self.events)
        self.assertEqual((m.STATE/'reference.bin').read_bytes(),poses())

    def test_failed_reference_does_not_stop_install_or_trigger_reinstall(self):
        for cause in (True,'timeout','invalid'):
            with self.subTest(cause=cause):
                self.ref_error=cause
                result=self.run_action('install')
                self.assertTrue(result['restarted'] and result['refs_pending'])
                self.assertTrue(self.run_action('inspect')['current'])
                self.assertTrue(self.run_action('query')['refs_pending'])
                self.assertTrue((m.STATE/'curl-fresh-install').exists())
                self.assertFalse((m.STATE/'reference.bin').exists())
                self.assertTrue((m.check_release()[0]/'reference.py').is_file())
                self.assertTrue(self.run_action('install')['unchanged'])
                self.assertFalse(m.skeleton_ready('linked=false refs_ready=false'))
                self.assertTrue(m.skeleton_ready('linked=true refs_ready=false'))
                self.run_action('disable')
                self.assertTrue(self.run_action('enable')['refs_pending'])
                self.run_action('uninstall')

    def test_late_reference_recovery_no_restart(self):
        self.legacy('Frame Finger Tuning')
        self.ref_error=True
        self.assertTrue(self.run_action('install')['refs_pending'])
        self.assertEqual(m.registrations(),1)
        m.save(m.STATE/'reference.bin',poses())
        (m.STATE/'reference-pending').unlink()
        self.assertFalse(self.run_action('query')['refs_pending'])
        self.assertTrue(self.run_action('install')['unchanged'])
        self.assertEqual(self.restarts,1)

    def test_missing_reference_does_not_relax_driver_verification(self):
        self.legacy('Frame Finger Tuning')
        self.ref_error=True
        with patch.object(m,'loaded',return_value=False),self.assertRaisesRegex(m.Problem,'verify'):
            self.run_action('install')
        self.assertEqual(m.LIB.read_bytes(),b'old')
        self.assertEqual(m.registrations(),1)

    def test_driver_diagnostics_excludes_paths_and_disabled_drivers(self):
        plugin=self.home/'third'
        plugin.mkdir()
        (plugin/'driver.vrdrivermanifest').write_text('{"name":"addon_A"}')
        self.registry.parent.mkdir(parents=True,exist_ok=True)
        self.registry.write_text(json.dumps(dict(external_drivers=[str(plugin)],log=[str(self.home)])))
        (self.home/'vrserver.txt').write_text('Not loading driver addon_A because it is disabled\nLoaded server driver addon_B (IServerTrackedDeviceProvider_004) from /private\nLoaded server driver cv (IServerTrackedDeviceProvider_004) from /private')
        self.assertEqual(m.driver_diagnostics(),dict(registered=['addon_A'],loaded=['addon_B'],owners={},hints=[]))
        (plugin/'driver.vrdrivermanifest').write_text('{"name":"00vrinput_test"}')
        (self.home/'vrserver.txt').write_text('Loaded server driver 00vrinput_test (IServerTrackedDeviceProvider_004) from /custom/Gunstock Buddy/test')
        report=m.driver_diagnostics()
        self.assertEqual(report['registered'],['00vrinput_test'])
        self.assertEqual(report['loaded'],['00vrinput_test'])
        self.assertEqual(report['owners'],{})
        self.assertEqual(report['hints'],['00vrinput','GunstockBuddy'])
    def test_input_preserves_zero_vs_absent_and_never_logs_values(self):
        m.STATE.mkdir(parents=True,exist_ok=True)
        (m.STATE/'compat-status.txt').write_text('FRAME_COMPAT_STATUS_1 1 active 255')
        path=m.STATE/'curl-status.txt'
        path.write_text('linked=true live=true refs_ready=true left_caps=[trigger=0.000/1 grip=-1.000/0 ring=0.320/3 private=0.999/1] right_caps=[]')
        with patch.object(m,'trace') as log:
            m.input_details()
            log.assert_any_call('route-active')
            log.assert_any_call('caps-state',7)
            log.assert_any_call('caps-left',7,5)
            log.assert_any_call('caps-right',0,0)
            self.assertNotIn('private',str(log.call_args_list))
            os.utime(path,(1,1))
            m.input_details()
            log.assert_called_with('caps-stale')

    def test_background_logs_only_import_known_format(self):
        self.run_action('install')
        (m.STATE/'reference-status.txt').write_text('private text\nFFT1 ref-right-fist 16 140 openvr\nFFT1 ref-left-open 13 70 openvr private\n')
        with patch.object(m,'trace') as log:
            self.run_action('query')
            log.assert_any_call('ref-right-fist','16','140','openvr')
            self.assertNotIn('private',str(log.call_args_list))

    def test_repair_preserves_calibration(self):
        self.run_action('install')
        (m.STATE/'thumb-calibration.txt').write_text('saved')
        (m.STATE/'curl-mode.txt').write_text('5')
        (m.STATE/'old.log').touch()
        (m.ROOT/'dashboard-launch').unlink()
        self.assertFalse(self.run_action('inspect')['current'])
        self.run_action('install')
        self.assertEqual((m.STATE/'thumb-calibration.txt').read_text(),'saved')
        self.assertEqual((m.STATE/'curl-mode.txt').read_text().strip(),'5')
        self.assertFalse((m.STATE/'old.log').exists())
        self.assertTrue(self.run_action('inspect')['current'])
    def test_reboot_failure_does_not_skip_repair(self):
        with patch.object(m,'restart_and_verify',side_effect=m.Problem('verify')):
            with self.assertRaisesRegex(m.Problem,'verify'):self.run_action('install')
        self.assertFalse(self.run_action('inspect')['current'])
        self.assertTrue(self.run_action('install')['restarted'])
        self.assertTrue(self.run_action('inspect')['current'])
    def test_restart_failure_restores_previous_generation(self):
        self.legacy('Frame Finger Tuning')
        with patch.object(m,'restart_and_verify',side_effect=m.Problem('verify')):
            with self.assertRaisesRegex(m.Problem,'verify'):self.run_action('install')
        self.assertEqual(m.LIB.read_bytes(),b'old')
        self.assertTrue((m.ROOT/'releases'/('a'*64)).exists())
        self.assertEqual((m.STATE/'preferences.txt').read_text(),'legacy')
        self.assertEqual(m.registrations(),1)

    def test_broken_settings_repaired_independently(self):
        self.run_action('install')
        (m.STATE/'preferences.txt').write_text('FRAME_FINGER_PROFILE_4 1')
        (m.STATE/'thumb-space.txt').write_text('saved')
        self.assertFalse(self.run_action('inspect')['current'])
        self.run_action('install')
        self.assertFalse((m.STATE/'preferences.txt').exists())
        self.assertEqual((m.STATE/'thumb-space.txt').read_text(),'saved')
        saved=list(m.ROOT.parent.glob('frame-finger-recovery-*/preferences.txt'))
        self.assertEqual(saved[0].read_text(),'FRAME_FINGER_PROFILE_4 1')
        self.assertTrue(self.run_action('inspect')['current'])

    def test_bad_poses_mode_and_launcher(self):
        self.run_action('install')
        for f,b in [(m.STATE/'reference.bin',bytes(3968)),(m.STATE/'curl-mode.txt',b'oops'),(m.ROOT/'dashboard-launch',b'')]:
            f.write_bytes(b)
            self.assertFalse(self.run_action('inspect')['current'])
            self.assertTrue(self.run_action('install')['restarted'])
            self.assertTrue(self.run_action('inspect')['current'])
            self.assertTrue(m.valid_reference(m.STATE/'reference.bin'))

    def test_old_and_new_driver_startup_status(self):
        self.run_action('install')
        self.assertTrue(m.skeleton_ready('mode=13 linked=true'))
        self.assertFalse(m.skeleton_ready('mode=13 linked=true refs_ready=false'))
        self.assertFalse(m.skeleton_ready('mode=13 linked=false refs_ready=true'))
        self.assertTrue(m.skeleton_ready('mode=13 linked=true refs_ready=true'))
        (m.STATE/'reference.bin').write_bytes(bytes(3968))
        self.assertFalse(m.skeleton_ready('mode=13 linked=true'))

    def test_smoothing_endpoints_survive_repair_and_reinstall(self):
        self.run_action('install')
        f=m.STATE/'smoothing.txt'
        for n in [0,40,100]:
            f.write_text(str(n))
            (m.ROOT/'dashboard-launch').unlink()
            self.run_action('install')
            self.assertEqual(f.read_text(),str(n))
            self.run_action('uninstall')
            self.run_action('install')
            self.assertEqual(f.read_text(),str(n))

    def test_changed_language_keeps_other_files(self):
        self.run_action('install')
        (m.STATE/'preferences.txt').write_text(PROFILE)
        (m.STATE/'thumb-space.txt').write_text('saved')
        (m.STATE/'language.txt').write_text('zh')
        self.run_action('uninstall')
        (m.STATE/'language.txt').write_text('en')
        self.run_action('install')
        self.assertEqual((m.STATE/'preferences.txt').read_text(),PROFILE)
        self.assertEqual((m.STATE/'thumb-space.txt').read_text(),'saved')
        self.assertFalse((m.STATE/'language.txt').exists())

    def test_unknown_origin_quarantines_calibration(self):
        self.run_action('install')
        (m.STATE/'preferences.txt').write_text(PROFILE)
        (m.ROOT/'selection.json').unlink()
        m.LIB.unlink()
        self.run_action('install')
        self.assertFalse((m.STATE/'preferences.txt').exists())
        saved=list(m.ROOT.parent.glob('frame-finger-recovery-*/preferences.txt'))
        self.assertEqual(saved[0].read_text(),PROFILE)

    def test_four_finger_source(self):
        self.run_action('install')
        for mode in range(32):
            self.assertEqual(m.valid_mode(str(mode).encode()),mode&3!=3)
        for invalid in (b'32',b'-1',b'00',b'3.0'):
            self.assertFalse(m.valid_mode(invalid))
        (m.STATE/'curl-mode.txt').write_text('29')
        self.run_action('disable')
        self.run_action('enable')
        self.assertEqual((m.STATE/'curl-mode.txt').read_text().strip(),'29')
        self.assertTrue(self.run_action('inspect')['current'])

    def test_disable_then_reinstall(self):
        for value in ('5','0','29','16'):
            self.run_action('install')
            (m.STATE/'curl-mode.txt').write_text(value)
            self.run_action('disable')
            self.run_action('uninstall')
            self.run_action('install')
            self.assertEqual((m.STATE/'curl-mode.txt').read_text().strip(),value)

    def test_failed_enable_disable_state(self):
        self.run_action('install')
        with patch.object(m,'close_panel',side_effect=m.Problem('busy')):
            with self.assertRaisesRegex(m.Problem,'busy'):self.run_action('disable')
        self.assertFalse(m.DISABLED.exists())
        self.assertEqual((m.STATE/'curl-mode.txt').read_text().strip(),'13')
        self.run_action('disable')
        with patch.object(m,'restart_and_verify',side_effect=m.Problem('verify')):
            with self.assertRaisesRegex(m.Problem,'verify'):self.run_action('enable')
        self.assertTrue(m.DISABLED.exists())
        self.assertEqual((m.STATE/'curl-mode.txt').read_text().strip(),'0')
        self.assertFalse(self.run_action('inspect')['current'])
        self.run_action('enable')
        self.assertTrue(self.run_action('inspect')['current'])

    def test_pairing_service_and_scripts(self):
        base=self.home/'.local/share/framecurl-auto'
        unit=self.home/'.config/systemd/user/framecurl-auto.service'
        unit.parent.mkdir(parents=True)
        unit.write_text('# FrameCurlAuto v1')
        (base/'pairs').mkdir(parents=True)
        ident='b'*32
        (base/'pairs'/ident).write_bytes(bytes(32))
        for n in ('auto-host.py','send-hand.py','leaf.key','leaf.pem'):(base/n).touch()
        (base/'port').write_text('12345')
        meta=dict(id=ident,port=12345,host=m.digest(base/'auto-host.py'),sender=m.digest(base/'send-hand.py'))
        with patch.object(m,'call',return_value=subprocess.CompletedProcess([],0)):
            self.assertTrue(m.peer_ready(meta))
            (base/'send-hand.py').write_text('updated')
            self.assertFalse(m.peer_ready(meta))
    def test_diagnostics_are_structured(self):
        result=subprocess.CompletedProcess([],1,stderr=b'private text\nFFT1 adddriver 1 50 failed\nPermission denied: sensitive path')
        with patch.object(m.sp,'run',return_value=result),patch.object(m,'trace') as emit:
            m.execute('install',[],30)
            self.assertEqual(emit.call_count,2)
            self.assertEqual(emit.call_args_list[0].args,('adddriver','1','50','failed'))
            self.assertEqual(emit.call_args.args[-1],'permission')
            self.assertNotIn('sensitive',str(emit.call_args_list))
    def test_foreign_files(self):
        self.legacy('Frame Finger Correction')
        m.desktop().write_text('private launcher')
        with self.assertRaisesRegex(m.Problem,'path'):self.run_action('install')
        self.assertEqual(m.desktop().read_text(),'private launcher')
        self.assertFalse(self.events)
    def test_malformed_registry(self):
        self.registry.write_text('{broken')
        with self.assertRaisesRegex(m.Problem,'registry'):self.run_action('install')
        self.assertEqual(self.registry.read_text(),'{broken')
        self.assertFalse(self.events)
if __name__=='__main__':unittest.main(verbosity=2)
