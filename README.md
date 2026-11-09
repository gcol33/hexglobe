
# hexglobe

*globes of hexagon grids drawn on the graphics card*

<!-- badges: start -->

[![License:
MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](https://opensource.org/licenses/MIT)
<!-- badges: end -->

hexglobe draws the interactive globes of
[hexify](https://gillescolling.com/hexify/), such as a hexagon grid over
the continents, as PNG images and SVG drawings from R, with no browser.

A globe from `hexify::hex_globe()` is an HTML widget that draws itself
in the browser through WebGPU. hexglobe draws the same globe offscreen
on the graphics card through [wgpu](https://wgpu.rs), the Rust
implementation of WebGPU, with the widget’s own shader and pipelines,
and returns the image as pixels or a PNG file. It also draws the same
view on the CPU as vector paths, for an SVG file that needs no graphics
card. hexify calls it from `hex_globe_png()` and `hex_globe_svg()`, so
you can save globes from a script or a report and choose their size in
pixels.

hexglobe supports:

- **Globes as PNG files.** `hexify::hex_globe_png()` renders a globe
  widget to a PNG file of a chosen size.
- **Globes as SVG files.** `hexify::hex_globe_svg()` writes the same
  view as vector paths: each layer is one path per colour and its lines
  are polylines, hidden behind the globe as the graphics card hides
  them.
- **Vulkan, Direct3D 12 and Metal.** The renderer draws on whichever
  graphics API wgpu finds on the machine, and `gpu_adapter()` names the
  graphics card and API in use.
- **Images as data.** `render_scene()` returns the pixels as red, green,
  blue and alpha bytes, `write_png()` and `read_png()` move them to and
  from PNG files, and `render_svg()` returns the SVG text of a scene.

The shader and the pipeline layout are read from the hexify widget at
render time, so hexglobe draws what the widget draws, and a change to
the widget’s drawing reaches hexglobe without a change here.

## Installation

hexglobe compiles Rust code. Install the build tools for your operating
system first:

| Operating system | Build tools |
|----|----|
| Windows | [Rtools](https://cran.r-project.org/bin/windows/Rtools/) matching your R version |
| macOS | Run `xcode-select --install` in Terminal |
| Debian / Ubuntu | Install `r-base-dev` |
| All | Rust’s `cargo` and `rustc`, from [rustup](https://rustup.rs) |

On Windows, add the Rust target that R’s toolchain links against:

``` sh
rustup target add x86_64-pc-windows-gnu
```

Check that R can find the compiler:

``` r
pkgbuild::has_build_tools(debug = TRUE)
```

Then install hexglobe:

``` r
# install.packages("pak")
pak::pak("gcol33/hexglobe")
```

The build runs `cargo` to compile the Rust library with wgpu and its
other Rust dependencies. On macOS the package links against Apple’s
Metal, QuartzCore and CoreGraphics frameworks, and on Linux against the
dynamic loader and threads libraries.

## Usage

1.  Build a grid with `hexify::hex_grid()` and a globe widget with
    `hexify::hex_globe()`.
2.  Save the globe as a PNG file with `hexify::hex_globe_png()` or as an
    SVG file with `hexify::hex_globe_svg()`, which draw it through
    hexglobe.
3.  Check which graphics card drew it with `gpu_adapter()`.

``` r
library(hexify)

grid <- hex_grid(resolution = 3)
globe <- hex_globe(grid)
hex_globe_png(globe, "globe.png")
hex_globe_svg(globe, "globe.svg", background = "white")
```

<p align="center">

<img src="man/figures/README-globe.svg" alt="Globe centred on Africa and Europe, with land in grey, an aperture 3 grid of resolution 3 drawn as blue hexagons, and the edges of the icosahedron faces as black lines" width="400">
</p>

The globe above is the SVG file. Both files are 800 by 800 pixels; the
`width` and `height` arguments set their size, and `scale` the pixels of
the PNG image per pixel of the view.

``` r
hexglobe::gpu_adapter()
#> [1] "NVIDIA GeForce RTX 5080 (Vulkan)"
```

The adapter is picked once per session, preferring a discrete graphics
card. The environment variables `WGPU_POWER_PREF` (`"low"` or `"high"`)
and `WGPU_BACKEND` (such as `"dx12"`, `"vulkan"` or `"metal"`), set
before the first globe is drawn, choose another.

## Documentation

- [Interactive
  Globe](https://gillescolling.com/hexify/articles/globe.html): the
  globe widget of hexify, which hexglobe draws offscreen.
- The help pages, listed by `help(package = "hexglobe")`, describe each
  function, including the layout of a scene.

## Getting help

Questions and bug reports go to the [GitHub
issues](https://github.com/gcol33/hexglobe/issues). A bug report is
easiest to act on with a small reproducible example, for instance made
with [reprex](https://reprex.tidyverse.org/), and the output of
`gpu_adapter()`.

## Support

> “Software is like sex: it’s better when it’s free.” — Linus Torvalds

I’m a PhD student who builds R packages in my free time because I
believe good tools should be free and open. I started these projects for
my own work and figured others might find them useful too.

If this package saved you some time, buying me a coffee is a nice way to
say thanks. It helps with my coffee addiction.

[![Buy Me A
Coffee](https://img.shields.io/badge/-Buy%20me%20a%20coffee-FFDD00?logo=buymeacoffee&logoColor=black)](https://buymeacoffee.com/gcol33)

## Acknowledgements

The drawing runs on [wgpu](https://wgpu.rs), the Rust implementation of
WebGPU, and the scenes and the shader come from
[hexify](https://gillescolling.com/hexify/).

## License

hexglobe is licensed under MIT.

## Citation

``` text
Colling G (2026). _hexglobe: Render 'hexify' Globes on the Graphics
Card Without a Browser_. R package version 0.2.0,
<https://github.com/gcol33/hexglobe>.
```

BibTeX:

``` bibtex
@Manual{colling2026hexglobe,
  title = {hexglobe: Render 'hexify' Globes on the Graphics Card Without a Browser},
  author = {Gilles Colling},
  year = {2026},
  note = {R package version 0.2.0},
  url = {https://github.com/gcol33/hexglobe},
}
```
