"""Synthetic local packet tests. No SteamVR or network connection required."""
import importlib.util
from pathlib import Path
import os, sys, struct, tempfile, unittest
from unittest.mock import patch
import threading, socket, time

if sys.platform.startswith('linux'):
    spec=importlib.util.spec_from_file_location("sender",Path(__file__).with_name("send-hand.py"))
    sender=importlib.util.module_from_spec(spec)
    spec.loader.exec_module(sender)

def hand(t,side,mode=13):
    return struct.pack('<QBB6x',t,mode,side)+bytes([side+1])*992

@unittest.skipUnless(sys.platform.startswith("linux"),"Linux driver transport")
class Direct(unittest.TestCase):
    def test_freshness_and_modes(self):
        f=sender.Frames()
        now=1_000_000_000
        for i in range(2):f.add(hand(now,i),now)
        p=f.packet(now,3)
        self.assertEqual((len(p),p[:6],p[8],p[1000]),(1992,b'FC01\r\x03',1,2))
        f.add(hand(now+25_000_000,0),now+25_000_000)
        self.assertEqual(f.packet(now+46_000_000,3)[5],3)
        f.add(hand(now,1),now+46_000_000)
        self.assertEqual(f.packet(now+49_000_000,3)[5],3)
        f.add(hand(now+50_000_000,1,5),now+50_000_000)
        self.assertEqual(f.packet(now+51_000_000,3)[4:6],bytes([5,2]))
        self.assertEqual(f.packet(now+55_000_000,0)[5],0)
        self.assertEqual(f.packet(now+57_000_000,3)[5],0)

    def test_hold_is_per_hand_and_never_refreshes_from_an_old_sample(self):
        f=sender.Frames()
        now=1_000_000_000
        for i in range(2):f.add(hand(now,i),now)
        f.add(hand(now+60_000_000,0),now+60_000_000)
        self.assertEqual(f.packet(now+89_000_000,3)[5],3)
        f.add(hand(now+5_000_000,1),now+90_000_000)
        self.assertEqual(f.packet(now+90_000_000,3)[5],1)
        self.assertEqual(f.packet(now+91_000_000,0)[5],0)
        self.assertEqual(f.packet(now+92_000_000,3)[5],0)

    def test_socket_without_action_focus(self):
        output=[]
        class Sink:
            def write(self,b):
                output.append(b)
                if len(output)>60 or (len(output)>2 and any(x[5]==3 for x in output[1:]) and b[5]==0):
                    raise BrokenPipeError()
            def flush(self):pass
        def worker():
            try:sender.direct(Sink(),root)
            except BrokenPipeError:pass
        with tempfile.TemporaryDirectory() as td, patch.object(sender,"driver",return_value=dict(pid=os.getpid(),live="true",linked="true",hands="3")):
            root=Path(td)
            path=root/"framecurl-v1.sock"
            thread=threading.Thread(target=worker,daemon=True)
            thread.start()
            for i in range(100):
                if path.exists():break
                time.sleep(.005)
            with socket.socket(socket.AF_UNIX,socket.SOCK_DGRAM) as sock:
                sock.connect(str(path))
                for side in range(2):sock.send(hand(time.monotonic_ns(),side))
            thread.join(4)
            self.assertFalse(thread.is_alive())
            self.assertEqual(output[0],b"FrameCurl-1\n")
            self.assertIn(3,[p[5] for p in output[1:]])
            self.assertEqual(output[-1][5],0)
            self.assertFalse(path.exists())

if __name__=="__main__":unittest.main()
