# The website's drawings

The balloon, the lantern, the clouds and the icon in `website/img`, and
the home screen icon `apple-touch-icon.png`, are drawn by code, not in a design program:

    node website/art/render.mjs              # all of them
    node website/art/render.mjs cloud-1      # one

- The balloon is `src/parts/balloon.js.html`, a shader that the page runs
  too: there it turns to the mouse and blinks. Its stills show until it is
  drawn, and where WebGL or motion is off. After changing the shader,
  render `balloon lantern icon touch` again, so that both stay the same picture.
- The clouds are `clouds.html`, a volume of noise with light through it.
  Their shapes and colors are in `render.mjs`.

Needs `google-chrome`, `node`, and Python with Pillow, which packs the
clouds small (`slim.py`). After changing the balloon
or the hero, run `screenshots/og.sh` as well.
