#!/usr/bin/env python3
"""Upload card artwork and preview it. Only runs `lightbeam flat`, which plans and never contacts the laser.

The page shows the command that engraves a card, for a person to paste in Terminal. Nothing here runs it."""
import base64, http.server, json, os, re, shlex, shutil, struct, subprocess, sys, tempfile, threading, urllib.parse, webbrowser
import xml.etree.ElementTree as ET

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
CARDS = os.path.join(ROOT, "cards")
APP = os.path.join(ROOT, "target", "release", "lightbeam")
PORT = 8765
LIMIT = 40 * 1024 * 1024
SVG = "http://www.w3.org/2000/svg"
XLINK = "http://www.w3.org/1999/xlink"
MATERIALS = ("color-card", "silver-card", "brass")
# Solid matches the fill proven in LightBurn on this laser: 0.03 mm lines, crossed.
FINISHES = {"solid": ["--tone", "solid", "--pitch", "0.03", "--passes", "2", "--turn", "90"], "shaded": []}
BUSY = threading.Lock()

PAGE = """<!doctype html><html lang="en"><meta charset="utf-8"><title>Laser Blaster Studio cards</title>
<style>
body{margin:0;font:16px/1.5 -apple-system,sans-serif;background:#f4f3ef;color:#1b1c20}
main{max-width:980px;margin:auto;padding:32px 24px;display:grid;grid-template-columns:minmax(0,1fr) 340px;gap:40px}
header{grid-column:1/-1}h1{margin:0;font-size:28px}h2{font-size:17px;margin:28px 0 4px}p{margin:.4em 0}ul{margin:0;padding-left:20px}
#drop{display:block;border:2px dashed #85868c;border-radius:12px;padding:44px 20px;text-align:center;cursor:pointer;background:#fff}
#drop.over,#drop:focus-within{border-color:#1257d6;background:#eaf1ff}
#file{position:absolute;opacity:0;width:1px;height:1px}
label.f{display:block;margin:16px 0 4px;font-weight:600}
select,input[type=text]{font:inherit;padding:8px;width:100%;box-sizing:border-box;border:1px solid #85868c;border-radius:6px;background:#fff}
#show{width:100%;border-radius:8px}pre{white-space:pre-wrap;overflow-wrap:anywhere;font-size:13px}
#cmd{background:#fff;border:1px solid #85868c;border-radius:6px;padding:10px;margin:8px 0}
button{font:inherit;padding:8px 16px;border:0;border-radius:6px;background:#1257d6;color:#fff;cursor:pointer}
.err{color:#a3180f}#warn{background:#fff1cc;border-radius:6px;padding:8px 10px}a{color:#1257d6}[hidden]{display:none!important}
@media(max-width:760px){main{grid-template-columns:minmax(0,1fr)}}
</style>
<main><header><h1>Upload a card</h1><p>This page only makes previews. It can't start the laser.</p></header>
<section>
<label id="drop"><input id="file" type="file" accept=".svg,.png,.jpg,.jpeg"><b>Drop your artwork here</b><br>or click to choose an SVG, PNG or JPG</label>
<p><a href="/template" download="card-template.svg">Download a blank card template</a></p>
<label class="f" for="on">Card</label>
<select id="on"><option value="color-card">Black or colored aluminum</option><option value="silver-card">Silver aluminum</option><option value="brass">Brass</option></select>
<div id="finishes"><label class="f" for="finish">Finish</label>
<select id="finish"><option value="solid">Solid art and text</option><option value="shaded">Shading and photos</option></select></div>
<label class="f" for="mark">Engrave</label>
<select id="mark"><option value="">Usual for this card</option><option value="light">The light parts of my artwork</option><option value="dark">The dark parts of my artwork</option></select>
<label class="f" for="area">Size in mm (blank for 53.98 x 85.6, or the artwork's own size on brass)</label>
<input id="area" type="text" placeholder="53.98x85.6">
<h2>Design tips</h2>
<ul><li>Black or colored cards: white art on black. White is engraved.</li>
<li>Silver cards and brass: black art on white. Black is engraved.</li>
<li>Text: 2 mm or taller, converted to outlines.</li>
<li>Lines and gaps: 0.25 to 0.3 mm or wider.</li>
<li>Keep art 2 to 3 mm in from the edge.</li>
<li>Embed pictures in an SVG. Linked ones are left out.</li></ul>
</section>
<section><p id="msg" aria-live="polite">Your preview will appear here.</p><p id="warn" hidden></p>
<div id="result" hidden><img id="show" alt="Preview of the engraved card"><pre id="log"></pre>
<h2>Engrave this card</h2><p>Paste this in Terminal. It fires the laser after you type <b>fire</b>, so have your glasses on first. Ctrl-C stops it.</p>
<pre id="cmd"></pre><button id="copy" type="button">Copy</button> <span id="copied" aria-live="polite"></span></div></section></main>
<script>
const $=i=>document.getElementById(i);let last=null,run=0;
async function send(){
 $('finishes').hidden=$('on').value!=='color-card';
 // Hide the old command at once, so it can never sit beside newer choices.
 $('result').hidden=true;$('warn').hidden=true;$('copied').textContent='';
 if(!last)return;const n=++run;$('msg').className='';$('msg').textContent='Making the preview...';
 const q=new URLSearchParams({name:last.name,on:$('on').value,finish:$('finish').value,mark:$('mark').value,area:$('area').value});
 try{const r=await fetch('/upload?'+q,{method:'POST',headers:{'X-LightBeam':'1'},body:last});const j=await r.json();if(n!==run)return;
 if(j.warning){$('warn').textContent=j.warning;$('warn').hidden=false}
 if(j.error)throw Error(j.error);
 $('msg').textContent='Saved as cards/'+j.saved+'.svg';$('show').src='data:image/png;base64,'+j.png;$('log').textContent=j.log;$('cmd').textContent=j.command;$('result').hidden=false}
 catch(e){if(n!==run)return;$('msg').className='err';$('msg').textContent=e.message}}
const take=f=>{if(f){last=f;$('finish').value=/\\.(png|jpe?g)$/i.test(f.name)?'shaded':'solid';send()}};
$('file').onchange=e=>{take(e.target.files[0]);e.target.value=''};
const d=$('drop');addEventListener('dragover',e=>{e.preventDefault();d.classList.add('over')});addEventListener('dragleave',()=>d.classList.remove('over'));
addEventListener('drop',e=>{e.preventDefault();d.classList.remove('over');take(e.dataTransfer.files[0])});
for(const i of['on','finish','mark','area'])$(i).onchange=send;
$('area').oninput=()=>{run++;$('result').hidden=true;if(last){$('msg').className='';$('msg').textContent='Press Return to update the preview.'}};
$('copy').onclick=async()=>{try{await navigator.clipboard.writeText($('cmd').textContent);$('copied').textContent='Copied'}
 catch{getSelection().selectAllChildren($('cmd'));$('copied').textContent='Press Cmd-C to copy'}};
</script></html>"""


def picture(data):
    return "png" if data[:8] == b"\x89PNG\r\n\x1a\n" else "jpeg" if data[:3] == b"\xff\xd8\xff" else None


def turned(tiff):
    """The orientation in an EXIF block, 1 to 8. 1 is upright, and the answer when there is none."""
    e = {b"II": "<", b"MM": ">"}.get(tiff[:2])
    try:
        at = struct.unpack_from(e + "I", tiff, 4)[0]
        for i in range(struct.unpack_from(e + "H", tiff, at)[0]):
            tag, _, _, value = struct.unpack_from(e + "HHIH", tiff, at + 2 + 12 * i)
            if tag == 0x112:
                return value if 1 <= value <= 8 else 1
    except (struct.error, TypeError):
        pass
    return 1


def measure(data, kind):
    """A picture's width and height as stored, and its EXIF orientation."""
    size, way, i = None, 1, 8 if kind == "png" else 2
    try:
        while kind == "png" and i < len(data):
            n, name = struct.unpack_from(">I4s", data, i)
            if name == b"IHDR":
                size = struct.unpack_from(">II", data, i + 8)
            elif name == b"eXIf":
                way = turned(data[i + 8:i + 8 + n])
            i += n + 12
        while kind == "jpeg" and not size:
            if data[i] != 0xFF:
                break
            mark = data[i + 1]
            if mark == 0xFF or mark == 1 or 0xD0 <= mark <= 0xD8:
                i += 1 if mark == 0xFF else 2
                continue
            n = struct.unpack_from(">H", data, i + 2)[0]
            if mark == 0xE1 and data[i + 4:i + 10] == b"Exif\0\0":
                way = turned(data[i + 10:i + 2 + n])
            elif 0xC0 <= mark <= 0xCF and mark not in (0xC4, 0xC8, 0xCC):
                size = struct.unpack_from(">HH", data, i + 5)[::-1]
            i += n + 2
    except (struct.error, IndexError):
        pass
    if not size or not all(size):
        raise ValueError("This picture can't be read. It may be damaged.")
    return *size, way


def wrap(data, kind):
    """A picture that fills the card, turned to suit it. Its edges may be cropped."""
    w, h, way = measure(data, kind)
    # From stored pixels to upright ones.
    move = {1: (1, 0, 0, 1, 0, 0), 2: (-1, 0, 0, 1, w, 0), 3: (-1, 0, 0, -1, w, h), 4: (1, 0, 0, -1, 0, h),
            5: (0, 1, 1, 0, 0, 0), 6: (0, 1, -1, 0, h, 0), 7: (0, -1, -1, 0, h, w), 8: (0, -1, 1, 0, 0, w)}[way]
    up = (h, w) if way > 4 else (w, h)
    x, y = (85.6, 53.98) if up[0] > up[1] else (53.98, 85.6)
    return (f'<svg xmlns="{SVG}" xmlns:xlink="{XLINK}" width="{x}mm" height="{y}mm" viewBox="0 0 {x} {y}">'
            f'<svg width="{x}" height="{y}" viewBox="0 0 {up[0]} {up[1]}" preserveAspectRatio="xMidYMid slice">'
            f'<image width="{w}" height="{h}" transform="matrix({" ".join(map(str, move))})" '
            f'xlink:href="data:image/{kind};base64,{base64.b64encode(data).decode()}"/></svg></svg>').encode()


def to_svg(data):
    """The card as SVG, and how many linked pictures it has. Pictures are wrapped; a guides layer is dropped."""
    kind = picture(data)
    if kind:
        return wrap(data, kind), 0
    try:
        root = ET.fromstring(data)
    except (ET.ParseError, ValueError, LookupError):
        raise ValueError("That file isn't an SVG, PNG or JPG I can read.")
    if root.tag != f"{{{SVG}}}svg":
        raise ValueError("That file isn't an SVG.")
    label = "{http://www.inkscape.org/namespaces/inkscape}label"
    hits = [(p, c) for p in root.iter() for c in list(p) if (c.get("id") or "").lower() == "guides" or (c.get(label) or "").lower() == "guides"]
    for p, c in hits:
        p.remove(c)
    links = [e.get("href") or e.get(f"{{{XLINK}}}href") or "" for e in root.iter() if e.tag in (f"{{{SVG}}}image", f"{{{SVG}}}feImage")]
    linked = sum(1 for h in links if h.strip() and not h.strip().lower().startswith(("data:", "#")))
    if hits:
        ET.register_namespace("", SVG)
        ET.register_namespace("xlink", XLINK)
        data = ET.tostring(root)
    return data, linked


def store(name, svg):
    """Save under a free name, or reuse the file that already holds these bytes. Returns the name without .svg."""
    stem = re.sub(r"[^A-Za-z0-9_-]+", "-", os.path.splitext(name)[0]).strip("-")[:60].strip("-") or "card"
    os.makedirs(CARDS, exist_ok=True)
    for f in sorted(os.listdir(CARDS), key=lambda f: (f != stem + ".svg", f)):
        # Other names could need care in a shell, so those files are not reused.
        if re.fullmatch(r"[A-Za-z0-9_][A-Za-z0-9_-]*\.svg", f) and os.path.getsize(os.path.join(CARDS, f)) == len(svg):
            with open(os.path.join(CARDS, f), "rb") as old:
                if old.read() == svg:
                    return f[:-4]
    n, s = 1, stem
    while any(os.path.exists(os.path.join(CARDS, s + e)) for e in (".svg", ".png")):
        n += 1
        s = f"{stem}-{n}"
    with open(os.path.join(CARDS, s + ".svg"), "xb") as f:
        f.write(svg)
    return s


class Page(http.server.BaseHTTPRequestHandler):
    def reply(self, code, body, kind="text/html; charset=utf-8"):
        self.send_response(code)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Cache-Control", "no-store")
        self.send_header("X-Content-Type-Options", "nosniff")
        self.send_header("X-Frame-Options", "DENY")
        self.end_headers()
        self.wfile.write(body)

    def answer(self, **j):
        self.reply(200, json.dumps(j).encode(), "application/json")

    def ours(self):
        """Whether the request is from this page, not from another site open in the browser."""
        hosts = (f"localhost:{PORT}", f"127.0.0.1:{PORT}")
        host, origin = self.headers.get("Host"), self.headers.get("Origin")
        return host in hosts and origin in (None, f"http://{host}")

    def do_GET(self):
        path = urllib.parse.urlparse(self.path).path
        if not self.ours():
            return self.reply(403, b"no")
        if path == "/":
            return self.reply(200, PAGE.encode())
        if path == "/template":
            try:
                with open(os.path.join(CARDS, "card-template.svg"), "rb") as f:
                    body = f.read()
            except OSError:
                return self.reply(404, b"The template is missing. It should be at cards/card-template.svg in the project folder.", "text/plain; charset=utf-8")
            return self.reply(200, body, "image/svg+xml")
        self.reply(404, b"not found")

    def do_POST(self):
        # Other sites cannot send the custom header without asking first, and this never agrees.
        if not self.ours() or self.headers.get("X-LightBeam") != "1":
            self.close_connection = True
            return self.reply(403, b"no")
        size = self.headers.get("Content-Length") or ""
        if not size.isdigit() or not 0 < int(size) <= LIMIT:
            self.close_connection = True
            return self.answer(error="Choose a file smaller than 40 MB.")
        data = self.rfile.read(int(size))
        q = {k: v[0] for k, v in urllib.parse.parse_qs(urllib.parse.urlparse(self.path).query).items()}
        warning = ""
        try:
            on, mark, area = q.get("on"), q.get("mark"), q.get("area", "").replace(" ", "")
            finish = q.get("finish") or ("shaded" if picture(data) else "solid")
            if on not in MATERIALS or mark not in (None, "light", "dark") or finish not in FINISHES:
                raise ValueError("Unknown card, finish or engrave setting.")
            if area and not re.fullmatch(r"[0-9]+(\.[0-9]+)?x[0-9]+(\.[0-9]+)?", area):
                raise ValueError("Write the size like 53.98x85.6.")
            options = ["--on", on] + (FINISHES[finish] if on == "color-card" else [])
            options += (["--mark", mark] if mark else []) + (["--area", area] if area else [])
            svg, linked = to_svg(data)
            if linked:
                warning = f"This SVG links to {linked} picture{'s' * (linked > 1)} instead of embedding {'them' if linked > 1 else 'it'}, so the engraving will miss {'them' if linked > 1 else 'it'}. Embed and export again."
            # Plan a temporary copy first, so a design that fails is never saved.
            with BUSY, tempfile.TemporaryDirectory() as tmp:
                trial, picked = os.path.join(tmp, "card.svg"), os.path.join(tmp, "card.png")
                with open(trial, "wb") as f:
                    f.write(svg)
                r = subprocess.run([APP, "flat", trial, *options, "--out", picked],
                                   cwd=ROOT, stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=120)
                if r.returncode:
                    raise ValueError((r.stderr or r.stdout).strip().replace(trial, "This design") or "The preview failed.")
                with open(picked, "rb") as f:
                    png = base64.b64encode(f.read()).decode()
                saved = store(q.get("name", ""), svg)
                shutil.copyfile(picked, os.path.join(CARDS, saved + ".png"))
            log = "\n".join(l for l in r.stdout.splitlines() if not l.startswith("Wrote"))
            command = f"cd {shlex.quote(ROOT)} && " + shlex.join(["./target/release/lightbeam", "fire", "flat", f"cards/{saved}.svg", *options])
            self.answer(saved=saved, log=log, png=png, command=command, warning=warning)
        except (ValueError, OSError, subprocess.TimeoutExpired) as e:
            self.answer(error=str(e), warning=warning)

    def log_message(self, *a):
        pass


if __name__ == "__main__":
    if not os.path.exists(APP):
        sys.exit("Build the lightbeam command first: cargo build --release")
    try:
        server = http.server.ThreadingHTTPServer(("127.0.0.1", PORT), Page)
    except OSError:
        sys.exit(f"Port {PORT} is busy. The upload page may already be open: http://localhost:{PORT}")
    print(f"Upload page: http://localhost:{PORT}\nLeave this window open while you use it. Press Ctrl-C to stop.")
    if "--no-open" not in sys.argv:
        webbrowser.open(f"http://localhost:{PORT}")
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
