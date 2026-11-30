#!/usr/bin/env python3
"""Look at a plate, so a claim about it is a measurement rather than a hope.

    python3 shot.py <view> [--pose 390] [--plate 2] [--click SELECTOR ...] [--w 1500]

Scrolls the artifact's own scroller to the plate and photographs the viewport,
and reports every console error — which is how a thrown selector or a missing
icon is caught before a reviewer finds it.
"""
import pathlib, sys
from playwright.sync_api import sync_playwright

args = sys.argv[1:]
view = args.pop(0) if args and not args[0].startswith('--') else 'first-entry'
opt = {'pose': None, 'plate': 0, 'click': [], 'w': 1500, 'h': 1000, 'out': None}
while args:
    k = args.pop(0).lstrip('-')
    if k == 'click': opt['click'].append(args.pop(0))
    else: opt[k] = args.pop(0)

here = pathlib.Path(__file__).parent / 'index.html'
out = opt['out'] or f"/tmp/ca-{view}-{opt['plate']}{'-' + opt['pose'] if opt['pose'] else ''}.png"

with sync_playwright() as p:
    b = p.chromium.launch()
    pg = b.new_page(viewport={'width': int(opt['w']), 'height': int(opt['h'])}, device_scale_factor=2)
    errs = []
    pg.on('console', lambda m: errs.append(m.text) if m.type == 'error' else None)
    pg.on('pageerror', lambda e: errs.append(str(e)))
    pg.goto(here.resolve().as_uri() + '#' + view)
    pg.wait_for_timeout(600)
    if opt['pose']:
        pg.click(f'.bar [data-w="{opt["pose"]}"]'); pg.wait_for_timeout(300)
    for sel in opt['click']:
        pg.click(sel); pg.wait_for_timeout(250)
    pg.evaluate("""(n) => {
      const v = document.querySelector('.view[data-on]');
      const plate = v.querySelectorAll('.plate')[n];
      if (plate) document.getElementById('scroller').scrollTop =
        plate.offsetTop - 16 + v.offsetTop;
    }""", int(opt['plate']))
    pg.wait_for_timeout(300)
    pg.screenshot(path=out)
    b.close()
print(out)
for e in dict.fromkeys(errs): print('CONSOLE:', e)
