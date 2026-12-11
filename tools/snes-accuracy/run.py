import json, os, shutil, subprocess, sys, tempfile, zipfile, hashlib, time, re, glob

from comparable_frame import analyse as analyse_frames
from frame_metric import parse_uniform, video_fields
from region import check_capture_canvas, region_for_country
ROOT=os.getcwd()
INFO=os.path.join(ROOT,'target/release/examples/snes-info')
CAPTURE=os.path.join(ROOT,'tools/snes-oracle/ares-capture.sh')
FRAME_DIFF=os.path.join(ROOT,'tools/snes-oracle/diff-frame.py')
AUDIO_DIFF=os.path.join(ROOT,'tools/snes-oracle/diff-audio-raw.py')
MANIFEST=os.environ.get('UNKO_MANIFEST','/tmp/opencode/compat-manifest.jsonl')
DEFAULT_DIR=os.environ.get('UNKO_SNES_DIR','/var/home/Lordra/ai/refs/Minerva_Myrient/No-Intro/Nintendo - Super Nintendo Entertainment System')
IPL=os.environ.get('UNKO_SNES_IPL','/var/home/Lordra/ai/refs/ares/ares/System/Super Famicom/ipl.rom')
LEDGER=os.environ.get('UNKO_ACC_LEDGER',os.path.join(ROOT,'compatibility/accuracy-snes.jsonl'))
FRAMES=int(os.environ.get('UNKO_ACC_FRAMES','120'))

def input_env():
    """Controller script passed to both engines (opt-in; off by default).

    UNKO_ACC_PRESS_START=<frame> is the minimal schedule: hold Start on port 1
    from that completed frame, which is enough to leave most boot/title screens.
    UNKO_ACC_JOYPAD0=<0x mask> / _FROM give any button and frame, and
    UNKO_ACC_JOYPAD_SEGMENTS="frame:mask,..." gives a timed sequence. Masks are
    written with a 0x prefix so both parsers (ours: hex, ares: base 0) agree.
    """
    mask=os.environ.get('UNKO_ACC_JOYPAD0')
    start=os.environ.get('UNKO_ACC_JOYPAD0_FROM','0')
    press=os.environ.get('UNKO_ACC_PRESS_START')
    segments=os.environ.get('UNKO_ACC_JOYPAD_SEGMENTS')
    env={}
    if mask is None and press is not None:
        mask='0x1000'  # Start
        start=press
    if mask is not None:
        env.update({'JOYPAD0':mask,'JOYPAD0_FROM':start,
                    'ARES_JOYPAD0':mask,'ARES_JOYPAD0_FROM':start})
    if segments:
        env.update({'JOYPAD0_SEGMENTS':segments,'ARES_JOYPAD_SEGMENTS':segments})
    return env
def canonical_crop(region):
    """The one canonical comparison window, independent of frame geometry.

    ares writes a fixed 564x242 (NTSC) or 564x288 (PAL) canvas. The comparable
    frame rule reduces every unko frame -- 224 progressive, 240 overscan,
    448/480 interlaced -- to the same 256x224 window and crops ares at
    `diff-frame.py`'s coordinates. That is why this no longer depends on the
    last frame's raw size: the per-frame geometry comes from
    `ours.idxseq.index`, and a title may change shape between frames.
    """
    if region == 'PAL':
        ares_height, x0, y0 = 288, 22, 29
    else:
        ares_height, x0, y0 = 242, 26, 9
    return {
        'ours_width': 256,
        'ours_height': 224,
        'ares_width': 564,
        'ares_height': ares_height,
        'x0': x0,
        'y0': y0,
        'sx': 2,
    }


TMP_ROOT=os.environ.get('UNKO_ACC_TMP','/var/home/Lordra/.cache/unko-snes-acc')
os.makedirs(TMP_ROOT,exist_ok=True)
TMP=tempfile.mkdtemp(prefix='run-',dir=TMP_ROOT)
os.makedirs(os.path.dirname(LEDGER), exist_ok=True)

def extract_rom(path):
    with zipfile.ZipFile(path) as z:
        names=[n for n in z.namelist() if n.lower().endswith(('.sfc','.smc','.swc','.fig')) and not n.endswith('/')]
        if not names: raise RuntimeError('no SNES member')
        data=z.read(names[0])
    # Strip a 512-byte copier header when present (ROM size % 1024 == 512).
    if len(data) % 1024 == 512:
        data=data[512:]
    out=os.path.join(TMP,'game.sfc')
    open(out,'wb').write(data)
    return out, hashlib.sha256(data).hexdigest()

def parse_pct(text, pattern):
    m=re.search(pattern,text)
    return float(m.group(1)) if m else None

def done_keys():
    paths=set(); shas=set()
    if os.path.exists(LEDGER):
        for line in open(LEDGER):
            try:
                row=json.loads(line)
                if row.get('path'): paths.add(row.get('path'))
                if row.get('sha256'): shas.add(row.get('sha256'))
            except Exception: pass
    return paths, shas

def rows_from_manifest():
    if os.path.exists(MANIFEST):
        m=[json.loads(l) for l in open(MANIFEST)]
        return [r for r in m if r['system']=='snes']
    out=[]
    for name in os.listdir(DEFAULT_DIR):
        if name.lower().endswith('.zip'):
            out.append({'system':'snes','format':'SNES','title':os.path.splitext(name)[0],'path':os.path.join(DEFAULT_DIR,name)})
    return out

def main(limit=None, frame_rule='last'):
    if frame_rule not in ('last','first-both-rendered'):
        raise ValueError(f'unknown frame rule {frame_rule!r}')
    rows=rows_from_manifest()
    rows.sort(key=lambda r:r['title'].casefold())
    done, done_shas=done_keys(); ledger=open(LEDGER,'a')
    started=time.time(); processed=0; ok=0; failed=0
    extra_env=input_env()
    for r in rows:
        if limit is not None and processed>=limit: break
        if r['path'] in done: continue
        processed+=1
        rec={'system':'snes','format':'SNES','title':r['title'],'path':r['path'],'oracle':'ares','frames':FRAMES,'tested':time.strftime('%Y-%m-%d')}
        try:
            rom,sha=extract_rom(r['path'])
            if sha in done_shas:
                processed-=1
                continue
            rec['sha256']=sha
            work=os.path.join(TMP,'run'); os.makedirs(work,exist_ok=True)
            ours_frame=os.path.join(work,'ours.raw'); ours_audio=os.path.join(work,'ours.f32')
            ours_idxseq=os.path.join(work,'ours.idxseq')
            env=os.environ.copy(); env.update({'FRAMES':str(FRAMES),'FRAME_OUT':ours_frame,'AUDIO_OUT':ours_audio,'TMPDIR':TMP})
            if frame_rule!='last':
                env['IDXSEQ_OUT']=ours_idxseq
            env.update(extra_env)
            p=subprocess.run([INFO,rom,IPL],capture_output=True,text=True,env=env)
            if p.returncode!=0: raise RuntimeError('ours: '+(p.stderr or p.stdout).strip()[:250])
            m=re.search(r'region:\s+(.+)', p.stdout)
            country=m.group(1).strip() if m else ''
            region=region_for_country(country)
            rec['region']=region
            rec['country']=country
            ares_dir=os.path.join(work,'ares'); os.makedirs(ares_dir,exist_ok=True)
            env=os.environ.copy(); env['ARES_RAW_AUDIO']=os.path.join(ares_dir,'raw.i16'); env['TMPDIR']=TMP
            # Pin the region unconditionally. Left unset, ares falls back to the
            # mia database, which has no entry for betas/protos/unlicensed/
            # homebrew and can then pick PAL for an NTSC header. That mismatch
            # used to be scored as if the capture were 242 lines.
            env['ARES_REGION']=region
            env.update(extra_env)
            # Capture the SAME frame index from ares. unko@N and ares@N are the
            # same emulated frame (measured 2026-12-04: FRAMES=122 vs ares 122 and
            # FRAMES=120 vs ares 120 both score 100.000%; 118..121 vs ares 122 all
            # score 0.000%). Do not add an offset here; it compares frame N with N+2.
            p=subprocess.run([CAPTURE,rom,str(FRAMES),ares_dir],capture_output=True,text=True,env=env)
            if p.returncode!=0: raise RuntimeError('ares: '+(p.stderr or p.stdout).strip()[:250])
            ares_frame=os.path.join(ares_dir,'frame.raw')
            # Refuse to score a canvas the chosen region did not produce.
            check_capture_canvas(ares_frame, region)
            size=os.path.getsize(ours_frame)
            if frame_rule=='first-both-rendered':
                # Select the first frame at which both sides rendered, then score
                # the two native-colour index streams on the same crop the RGBA
                # comparator uses. A blank pair cannot be selected, so it cannot
                # score 100.
                decision=analyse_frames(
                    ours_idxseq,
                    os.path.join(ares_dir,'frame.raw.idxseq'),
                    **canonical_crop(region),
                )
                rec.update({
                    'frame_rule':decision['frame_rule'],
                    'selected_frame':decision['selected_frame'],
                    'selected_geometry':decision['selected_geometry'],
                    'selected_reduction':decision['selected_reduction'],
                    'co_rendered_frames':decision['co_rendered_frames'],
                    'content_class':decision['content_class'],
                    'ours_rendered_frames':decision['ours_rendered_frames'],
                    'ares_rendered_frames':decision['ares_rendered_frames'],
                    'reduced_frames':decision['reduced_frames'],
                    'unsupported_frames':decision['unsupported_frames'],
                    'hires_frames':decision['hires_frames'],
                    'geometry_unsupported_frames':decision['geometry_unsupported_frames'],
                })
                if decision['content_class']=='both-rendered':
                    rec.update({'video_pct':decision['video_pct'],'uniform':'no','video_metric':'index'})
                else:
                    # A named finding is not a score; never record 100.000 for a
                    # blank-equal or one-side-blank window.
                    rec.update({'video_pct':None,'uniform':'excluded','video_metric':'index'})
            else:
                if region=='PAL':
                    if size==256*224*4:
                        fcmd=['python3',FRAME_DIFF,ours_frame,ares_frame,'--ares-h','288','--x0','22','--y0','29']
                    elif size==256*240*4:
                        fcmd=['python3',FRAME_DIFF,ours_frame,ares_frame,'--ours-h','240','--ares-h','288','--x0','22','--y0','29']
                    elif size==512*224*4:
                        fcmd=['python3',FRAME_DIFF,ours_frame,ares_frame,'--ours-w','512','--sx','1','--ares-h','288','--x0','22','--y0','29']
                    elif size==512*240*4:
                        fcmd=['python3',FRAME_DIFF,ours_frame,ares_frame,'--ours-w','512','--ours-h','240','--sx','1','--ares-h','288','--x0','22','--y0','29']
                    else:
                        raise RuntimeError(f'unsupported frame geometry {size} bytes')
                else:
                    if size==256*224*4:
                        fcmd=['python3',FRAME_DIFF,ours_frame,ares_frame]
                    elif size==256*240*4:
                        fcmd=['python3',FRAME_DIFF,ours_frame,ares_frame,'--ours-h','240','--ares-h','242','--y0','1']
                    elif size==512*224*4:
                        fcmd=['python3',FRAME_DIFF,ours_frame,ares_frame,'--ours-w','512','--sx','1']
                    elif size==512*240*4:
                        fcmd=['python3',FRAME_DIFF,ours_frame,ares_frame,'--ours-w','512','--ours-h','240','--ares-h','242','--y0','1','--sx','1']
                    else:
                        raise RuntimeError(f'unsupported frame geometry {size} bytes')
                f=subprocess.run(fcmd,capture_output=True,text=True)
                video=parse_pct(f.stdout,r'exact:\s+\d+\s+\(([0-9.]+)%\)')
                if video is None: raise RuntimeError('frame diff: '+(f.stdout+f.stderr).strip()[:250])
                uniform=parse_uniform(f.stdout)
                rec.update(video_fields(video,uniform))
            a=subprocess.run(['python3',AUDIO_DIFF,ours_audio,env['ARES_RAW_AUDIO']],capture_output=True,text=True)
            audio=parse_pct(a.stdout,r'([0-9.]+)% identical')
            rec.update({'audio_pct':audio,'status':'ok'}); ok+=1
        except Exception as e:
            rec['status']='error'; rec['error']=re.sub(r'/tmp/[^: ]+','<tmp>',str(e))[:300]; failed+=1
        ledger.write(json.dumps(rec)+'\n'); ledger.flush(); os.fsync(ledger.fileno())
        # Remember this path for the rest of this run too, so a manifest that lists
        # the same ROM twice cannot append duplicate ledger lines. (Deliberately do
        # not seed done_shas here: distinct titles with byte-identical content are
        # still distinct ledger rows, e.g. the two Super Tetris 2 Gentei Ban entries.)
        done.add(r['path'])
        shutil.rmtree(os.path.join(TMP,'run'), ignore_errors=True)
        if processed%5==0:
            rate=processed/(time.time()-started)
            print(f'{processed} processed, {ok} ok, {failed} failed, {rate:.2f}/s', flush=True)
    print(f'done {processed} in {time.time()-started:.1f}s ({ok} ok, {failed} failed)', flush=True)

def parse_args(argv=None):
    import argparse
    parser=argparse.ArgumentParser(description='Run the SNES accuracy sample.')
    parser.add_argument('limit', nargs='?', type=int, default=None,
                        help='process at most this many ROMs')
    parser.add_argument('--frame-rule', choices=('last','first-both-rendered'),
                        default=os.environ.get('UNKO_ACC_FRAME_RULE','last'),
                        help="'last' keeps the fixed last-frame RGBA score (default); "
                             "'first-both-rendered' selects the first frame where "
                             "neither side is uniform and scores native indices there")
    return parser.parse_args(argv)

if __name__=='__main__':
    args=parse_args()
    main(args.limit, frame_rule=args.frame_rule)
