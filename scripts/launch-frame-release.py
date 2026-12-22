"""Start the selected Frame Finger Correction release using shared user state."""
import argparse
import fcntl
import hashlib
import importlib.util
import json
import logging
from logging.handlers import RotatingFileHandler
from pathlib import Path
import pwd
import os
import re
import sys
import stat

sys.dont_write_bytecode = True
FRAME_FINGER_PROJECT = 'WhitefoxQAQ/frame-finger-tuning'
FRAME_FINGER_VERSION = '1.1.0'

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument('--version', action='store_true')
parser.add_argument('--check', action='store_true')
parser.add_argument('--check-home', type=Path)
args = parser.parse_args()
if args.check_home and not args.check:
    parser.error('--check-home requires --check')
home = args.check_home.resolve() if args.check_home else Path(pwd.getpwuid(os.getuid()).pw_dir)
root = home / '.local/share/frame-finger-release'
release = Path(__file__).resolve().parent
selected = json.loads((root / 'selection.json').read_text())['current']
if not re.fullmatch(r'[a-f0-9]{64}', selected) or release != root / 'releases' / selected:
    parser.error('Launcher is not in the selected release')
manifest = json.loads((release / 'payload.json').read_text())
if hashlib.sha256(json.dumps(manifest, sort_keys=True).encode()).hexdigest() != selected:
    parser.error('Release manifest does not match selection')
for name in ('reference.py', 'frame-standalone-session.py', 'frame-finger-beta-agent.py',
             'frame-finger-settings-beta', 'driver_frame_finger_standalone.so'):
    path = release / name
    if path.is_symlink():
        parser.error(f'Unexpected symlink: {name}')
    with path.open('rb') as stream:
        if hashlib.file_digest(stream, 'sha256').hexdigest() != manifest[name]:
            parser.error(f'Installed file differs: {name}')
if args.version:
    print(FRAME_FINGER_VERSION)
    raise SystemExit(0)
if args.check:
    print('Frame Finger Correction: selected release verified')
    raise SystemExit(0)
state = root / 'state'
if (state/'settings-ui/pc-disabled.json').exists():
    raise SystemExit(0)
for directory in (state / 'settings-ui', state / 'scalar-audit'):
    if directory.resolve() != directory:
        parser.error('State path must not contain symlinks')
    directory.mkdir(parents=True, exist_ok=True)
with (state / 'settings-ui/session.lock').open('a') as lock:
    try:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except BlockingIOError:
        req = state / 'settings-ui/show-panel.req'
        def wake_log(status):
            print('panel launcher ' + status, file=sys.stderr, flush=True)
            try:
                flags = os.O_APPEND | os.O_CREAT | os.O_WRONLY | os.O_NOFOLLOW | os.O_NONBLOCK
                with os.fdopen(os.open(req.with_name('panel-wake.log'), flags, 0o600), 'a') as out:
                    info = os.fstat(out.fileno())
                    if not stat.S_ISREG(info.st_mode) or info.st_uid != os.getuid() or info.st_nlink != 1:
                        return
                    if info.st_size > 65536:
                        out.truncate(0)
                    print('panel launcher ' + status, file=out)
            except OSError:
                pass

        # Coalesce launches without touching an existing file or following a link.
        try:
            os.close(os.open(req, os.O_CREAT | os.O_EXCL | os.O_WRONLY | os.O_NOFOLLOW, 0o600))
            wake_log('queued')
        except FileExistsError:
            if req.is_symlink() or not req.is_file():
                wake_log('invalid')
                parser.error('Invalid panel wake request')
            wake_log('coalesced')
        except OSError as error:
            wake_log(f'failed code={error.errno}')
            raise SystemExit(1)
        raise SystemExit(0)
    spec = importlib.util.spec_from_file_location('frame_session', release / 'frame-standalone-session.py')
    session = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(session)
    session.BASE = state
    handler = RotatingFileHandler(state / 'settings-ui/standalone.log',
                                  maxBytes=256 * 1024, backupCount=2)
    session.log.addHandler(handler)
    session.log.setLevel(logging.INFO)
    session.main(release)
