# hexglobe 0.2.0

* `render_svg()` draws a scene as an SVG drawing on the CPU, with no graphics
  card. Points are placed and projected as the shader's vertex stages place
  them, the opaque meshes hide what lies behind them as the depth test does,
  and each layer becomes one path per colour, its triangles joined into the
  outline of their union, and its lines joined into polylines. The cells of
  an ISEA grid are given as a mesh and border lines, since the graphics card
  finds them per pixel. hexify calls it from `hex_globe_svg()`.
* A scene can carry a `background` colour, which `render_scene()` clears the
  image to and `render_svg()` draws behind the globe.

# hexglobe 0.1.0

* First version: `render_scene()` draws a globe scene of hexify offscreen
  through wgpu, `gpu_adapter()` names the graphics card, and `write_png()`
  and `read_png()` move images to and from PNG files.
