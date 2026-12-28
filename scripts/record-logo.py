"""Record the logo reveal (the fire splash) of the interface, and a still of the page after it.

Run after `cargo xtask ui` and with the interface served at $URL (default http://127.0.0.1:8080/index.html).
Writes docs/screenshots/logo-reveal.mp4, logo-reveal.gif and desktop-ui.png.
"""
import os
import pathlib
import shutil
import subprocess

from playwright.sync_api import sync_playwright

root = pathlib.Path(__file__).resolve().parents[1]
out = root / "docs" / "screenshots"
out.mkdir(parents=True, exist_ok=True)
tmp = pathlib.Path("/tmp/caius-recording")
shutil.rmtree(tmp, ignore_errors=True)
url = os.environ.get("URL", "http://127.0.0.1:8080/index.html")
size = {"width": 1280, "height": 800}

with sync_playwright() as p:
    browser = p.chromium.launch(args=["--use-angle=swiftshader", "--enable-unsafe-swiftshader", "--ignore-gpu-blocklist"])
    context = browser.new_context(viewport=size, record_video_dir=str(tmp), record_video_size=size)
    page = context.new_page()
    page.goto(url)
    page.wait_for_timeout(7000)  # the reveal is about 2.3 s; the rest is the page settling
    page.screenshot(path=str(out / "desktop-ui.png"))
    video = page.video.path()
    context.close()
    browser.close()

# The video starts when the page is opened, so the first seconds are the reveal.
subprocess.run(["ffmpeg", "-y", "-loglevel", "error", "-i", str(video), "-t", "6",
                "-c:v", "libx264", "-pix_fmt", "yuv420p", "-movflags", "+faststart",
                str(out / "logo-reveal.mp4")], check=True)
subprocess.run(["ffmpeg", "-y", "-loglevel", "error", "-i", str(out / "logo-reveal.mp4"),
                "-vf", "fps=15,scale=960:-1:flags=lanczos,split[a][b];[a]palettegen[p];[b][p]paletteuse",
                str(out / "logo-reveal.gif")], check=True)
print("recorded", video)
