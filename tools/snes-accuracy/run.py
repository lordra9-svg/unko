import json, os, shutil, subprocess, sys, tempfile, zipfile, hashlib, time, re, glob

from comparable_frame import analyse as analyse_frames
from frame_crop import frame_crop_args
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
# Coprocessor firmware (the NEC DSP-1 and friends) is copyrighted and never
# committed, so a DSP cart can only be measured when the operator has the image
# locally. Resolve it explicitly instead of inheriting whatever the caller's
# shell happened to export: a batch measured with the firmware and one measured
# without it are not comparable, and the difference looks exactly like a
# rendering regression (Deae Tonosama and both Indy Car Challenge images hang on
# the DSP handshake and present black frames when it is missing).
DSP1_ROM=os.environ.get('UNKO_DSP1_ROM','/var/home/Lordra/ai/refs/ares/mia/Firmware/Super Famicom/dsp1.rom')
DSP_FIRMWARE_DIR=os.path.dirname(DSP1_ROM)
DSP2_ROM=os.environ.get('UNKO_DSP2_ROM',os.path.join(DSP_FIRMWARE_DIR,'dsp2.rom'))
DSP3_ROM=os.environ.get('UNKO_DSP3_ROM',os.path.join(DSP_FIRMWARE_DIR,'dsp3.rom'))
DSP4_ROM=os.environ.get('UNKO_DSP4_ROM',os.path.join(DSP_FIRMWARE_DIR,'dsp4.rom'))
CX4_ROM=os.environ.get('UNKO_CX4_ROM','/var/home/Lordra/ai/refs/ares/ares/System/Super Famicom/cx4.rom')
ST018_ROM=os.environ.get('UNKO_ST018_ROM','/var/home/Lordra/ai/refs/ares/ares/System/Super Famicom/st018.rom')

# The header cartridge type $03/$04/$05 only says "NEC DSP family"; the chip
# revision is a board property. ares' game database selects DSP2/DSP3/DSP4 for
# these documented titles; the runner mirrors that deterministically by
# SHA-256/content identity instead of probing or score-matching against ares.
DSP_CHIP_BY_SHA={
    'e68eaed4eae2b1236264c0307b14bb2872e57471a166294e96ae56b7ba1a5e57':'DSP2',  # Dungeon Master (Europe)
    '5c5e49edd42f3f9d1dac0f6dd484b6bdc27c2d2b012d1ce798371861a3744703':'DSP2',  # Dungeon Master (Japan)
    '35ff99319ecc7ce1216c5096f46fcc11659254d570614d683f0f8ef773ed75b8':'DSP2',  # Dungeon Master (Japan) (Rev 1)
    '2dfc2e037679a62a960dab9682bca6d1b2737f603edd336c8b2fdf05db10cc07':'DSP2',  # Dungeon Master (USA)
    '0cfea1ceee12d8276fedaf08f64e9413dccbd71ab83ae404b10276b893d46f6d':'DSP3',  # SD Gundam GX (Japan)
    '7611e662666a33a9fca7569f26f85faeb687470b0d64ae853de411c0885000f7':'DSP4',  # Planet's Champ TG 3000 (Japan)
    '4d7c81b0bad57a4c1c410fae4e58cd95fe25c29d7fb922778530cd457b5502e7':'DSP4',  # Top Gear 3000 (Europe)
    '6be49983976564f1fd9eff2f14f5bb41d3a0ff48573e39318088ecce286aca62':'DSP4',  # Top Gear 3000 (USA)
}
DSP_CHIP_BY_TITLE=(
    ('dungeon master','DSP2'),
    ('sd gundam gx','DSP3'),
    ('top gear 3000','DSP4'),
    ("planet's champ tg 3000",'DSP4'),
)

def dsp_chip_for(sha256, title):
    """Concrete NEC DSP chip for a cartridge, from its documented identity."""
    if sha256 in DSP_CHIP_BY_SHA:
        return DSP_CHIP_BY_SHA[sha256]
    folded=(title or '').casefold()
    for prefix, chip in DSP_CHIP_BY_TITLE:
        if folded.startswith(prefix):
            return chip
    return 'DSP1'

def dsp_firmware_for(sha256, title):
    """Path of the firmware image for a DSP-family cartridge, or None."""
    chip=dsp_chip_for(sha256, title)
    if chip=='DSP1':
        return DSP1_ROM
    # Explicit operator overrides win: the legacy UNKO_DSP1_ROM overrides all
    # NEC DSP carts (backwards compatible), and per-chip UNKO_DSPn_ROM overrides
    # a single chip when set.
    explicit={'DSP2':os.environ.get('UNKO_DSP2_ROM'),
              'DSP3':os.environ.get('UNKO_DSP3_ROM'),
              'DSP4':os.environ.get('UNKO_DSP4_ROM')}.get(chip)
    if explicit:
        return explicit
    if os.environ.get('UNKO_DSP1_ROM'):
        return DSP1_ROM
    return {'DSP2':DSP2_ROM,'DSP3':DSP3_ROM,'DSP4':DSP4_ROM}[chip]

def dsp_firmware_env(sha256, title):
    """Environment for the selected DSP firmware, only when the file exists."""
    path=dsp_firmware_for(sha256, title)
    if path and os.path.exists(path):
        return {'DSP1_ROM':path}
    return {}

def firmware_env():
    """Firmware images for the non-DSP cores, when they are available."""
    env={}
    for key, path in (('CX4_ROM', CX4_ROM), ('ST018_ROM', ST018_ROM)):
        if path and os.path.exists(path):
            env[key]=path
    return env

def coprocessor_warning(title, stdout, env):
    """Warning for a firmware cart measured without its image, else None."""
    m=re.search(r'^coprocessor:\s+(\S+)', stdout, re.M)
    if not m: return None
    name=m.group(1)
    if env.get(f'{name}_ROM'): return None
    return (f'warning: {title}: cartridge declares the {name} coprocessor but no firmware image was '
            'resolved, so the frames measure a hung core, not a rendering difference')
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

def compare_interlaced_last(ours_path, ares_path, region, offset, width, height, flags):
    # unko stores one field in an interleaved 448/480-high buffer; ares stores
    # both fields interleaved in a 564x484 (NTSC) or 564x576 (PAL) canvas.
    # Pick the parity unko flagged and compare the canonical 256x224 window.
    ares_bytes = os.path.getsize(ares_path)
    canvases = {564 * 242 * 4: (564, 242), 564 * 484 * 4: (564, 484),
                564 * 288 * 4: (564, 288), 564 * 576 * 4: (564, 576)}
    if ares_bytes not in canvases:
        raise RuntimeError(f"ares canvas does not match region {region}: captured {ares_bytes} bytes")
    ares_w, ares_h = canvases[ares_bytes]
    if ares_h not in (484, 576):
        raise RuntimeError(f"interlaced unko frame but ares canvas {ares_w}x{ares_h}")
    field = 1 if flags & 0x08 else 0
    overscan = bool(flags & 0x04)
    y0 = 9 if region == "NTSC" else 29
    x0 = 26 if region == "NTSC" else 22
    # ares doubles 256-wide output (x*2) but writes 512 hires pixels 1:1 at x0.
    scale = 2 if width == 256 else 1
    total = width * 224
    ours = open(ours_path, "rb").read()
    ares = open(ares_path, "rb").read()
    same = 0
    first_ours = first_ares = None
    ours_uniform = ares_uniform = True
    for y in range(224):
        src = 2 * (y + (9 if overscan else 0)) + field
        ro = src * width * 4  # FRAME_OUT holds this frame only
        ra = ((2 * (y + y0) + field) * ares_w + x0) * 4
        for x in range(width):
            po = ours[ro + x * 4:ro + x * 4 + 4]
            ax = ra + x * scale * 4
            pa = ares[ax:ax + 4]
            if first_ours is None:
                first_ours, first_ares = po, pa
            if po == pa:
                same += 1
            if po != first_ours:
                ours_uniform = False
            if pa != first_ares:
                ares_uniform = False
    video = 100.0 * same / total
    if ours_uniform and ares_uniform:
        uniform = "equal" if first_ours == first_ares else "differing"
    elif ours_uniform or ares_uniform:
        uniform = "mixed"
    else:
        uniform = "no"
    return video, uniform
def main(limit=None, frame_rule='last'):
    if frame_rule not in ('last','first-both-rendered'):
        raise ValueError(f'unknown frame rule {frame_rule!r}')
    rows=rows_from_manifest()
    rows.sort(key=lambda r:r['title'].casefold())
    done, done_shas=done_keys(); ledger=open(LEDGER,'a')
    started=time.time(); processed=0; ok=0; failed=0
    extra_env=input_env(); extra_env.update(firmware_env())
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
            row_env=dict(extra_env); row_env.update(dsp_firmware_env(sha,r['title']))
            work=os.path.join(TMP,'run'); os.makedirs(work,exist_ok=True)
            ours_frame=os.path.join(work,'ours.raw'); ours_audio=os.path.join(work,'ours.f32')
            ours_idxseq=os.path.join(work,'ours.idxseq')
            env=os.environ.copy(); env.pop('DSP1_ROM',None)
            env.update({'FRAMES':str(FRAMES),'FRAME_OUT':ours_frame,'AUDIO_OUT':ours_audio,'TMPDIR':TMP,'IDXSEQ_OUT':ours_idxseq})
            env.update(row_env)
            p=subprocess.run([INFO,rom,IPL],capture_output=True,text=True,env=env)
            if p.returncode!=0: raise RuntimeError('ours: '+(p.stderr or p.stdout).strip()[:250])
            warning=coprocessor_warning(r['title'],p.stdout,env)
            if warning:
                print(warning,flush=True)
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
            env.update(row_env)
            # Capture the SAME frame index from ares, without skipping its first
            # present. ares' first present matches unko frame 0 (verified
            # 2026-12-15: Gokinjo Boukentai at FRAMES=1 matches ares capture 1 at
            # 100.000% with no ARES_SKIP_POWERON), so capture FRAMES presents and
            # compare the last frame index N with N. The old skip + FRAMES+1 rule
            # was compensating for the DMA frame-boundary overrun fixed in
            # 8a4df685 and for the mistaken assumption that the first present was
            # a power-on frame our core never shows.
            capture_frames = FRAMES
            p=subprocess.run([CAPTURE,rom,str(capture_frames),ares_dir],capture_output=True,text=True,env=env)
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
                index_path=ours_idxseq+".index"
                lines=[l.split() for l in open(index_path) if l.strip() and not l.startswith("#")]
                last=lines[-1]
                last_offset=int(last[1])//2
                last_w,last_h,last_flags=int(last[2]),int(last[3]),int(last[4])
                ares_bytes=os.path.getsize(ares_frame)
                ares_interlaced=ares_bytes in (564*484*4,564*576*4)
                last_interlaced=last_h in (448,480)
                if last_interlaced != ares_interlaced:
                    # The two engines are in different video modes at the final
                    # frame, so no field of one corresponds to the other.
                    rec.update({"video_pct":None,"content_class":"geometry-unsupported"})
                elif last_interlaced:
                    # 256- or 512-wide: select the flagged field on both sides.
                    video,uniform=compare_interlaced_last(
                        ours_frame,ares_frame,region,last_offset,last_w,last_h,last_flags)
                    rec.update(video_fields(video,uniform))
                elif last_w==512 and last_h not in (224,240):
                    rec.update({"video_pct":None,"content_class":"hires-unsupported"})
                else:
                    # One crop table for every geometry (frame_crop.py). A 240-row
                    # frame is compared against ares row 0 (NTSC) / 20 (PAL), not the
                    # progressive 9 / 29 and not the 1 this runner used before
                    # 2026-12-10: ares puts the overscan field at the top of its dump,
                    # so row 1 shifted every compared row by one and row 9 does not fit.
                    fcmd=['python3',FRAME_DIFF,ours_frame,ares_frame]+frame_crop_args(region,size)
                    f=subprocess.run(fcmd,capture_output=True,text=True)
                    video=parse_pct(f.stdout,r'exact:\s+\d+\s+\(([0-9.]+)%\)')
                    if video is None: raise RuntimeError('frame diff: '+(f.stdout+f.stderr).strip()[:250])
                    uniform=parse_uniform(f.stdout)
                    rec.update(video_fields(video,uniform))
            a=subprocess.run(['python3',AUDIO_DIFF,ours_audio,env['ARES_RAW_AUDIO']],capture_output=True,text=True)
            audio=parse_pct(a.stdout,r'([0-9.]+)% identical')
            rec.update({'audio_pct':audio,'status':'ok'}); ok+=1
        except Exception as e:
            message=str(e)
            if 'ROM image is too small' in message or 'no valid SNES header' in message:
                rec.update({'status':'ok','video_pct':None,'content_class':'unsupported-image','note':message[:300]})
            elif 'incomplete ares capture' in message:
                rec.update({'status':'ok','video_pct':None,'content_class':'ares-capture-failed',
                            'note':'the oracle capture did not finish: '+message[:200]})
            else:
                rec['status']='error'; rec['error']=re.sub(r'/tmp/[^: ]+','<tmp>',message)[:300]; failed+=1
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
