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
* `render_svg()` cuts meshes and lines at the near and far planes and at the
  edges of the image, as the graphics card does: a triangle with a corner
  behind the camera is drawn up to the near plane, and no path runs far off
  the image.
* A line under a pixel wide is drawn in an SVG as wide and as faint as the
  shader covers it, down to a line of width 0.
* A line that opaque meshes hide along its middle is drawn in an SVG as its
  visible parts, and one they hide wholly leaves no path.
* Thinning the points of an SVG path keeps curves whose points lie closer
  together than its tolerance, and every point it drops lies within a tenth of
  a pixel of the path drawn.
* An SVG can be written at any size: the memory and time spent on finding what
  the opaque meshes hide no longer grow with the image beyond 4096 by 4096
  pixels. A very large image used to end the R session.
* `render_scene()` refuses a shader the graphics card does not take every time
  it is given, with the same reason.
* A scene or layer without names is refused with the name of the element that
  is missing.

# hexglobe 0.1.0

* First version: `render_scene()` draws a globe scene of hexify offscreen
  through wgpu, `gpu_adapter()` names the graphics card, and `write_png()`
  and `read_png()` move images to and from PNG files.
