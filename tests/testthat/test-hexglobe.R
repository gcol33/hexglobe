# tests/testthat/test-hexglobe.R

test_that("an image survives a PNG round trip", {
  rgba <- as.raw(c(255, 0, 0, 255, 0, 128, 255, 64, 1, 2, 3, 0,
                   10, 20, 30, 40, 50, 60, 70, 80, 90, 100, 110, 120))
  image <- list(rgba = rgba, width = 3L, height = 2L)
  file <- tempfile(fileext = ".png")
  on.exit(unlink(file))
  expect_equal(write_png(image, file), file)
  expect_equal(readBin(file, "raw", 4)[2:4], charToRaw("PNG"))
  expect_equal(read_png(file), image)
})

test_that("an image of the wrong size is refused", {
  expect_error(write_png(list(rgba = raw(12), width = 2L, height = 2L), tempfile()),
               "width x height")
  expect_error(read_png(textConnection("x")))
})

skip_without_adapter <- function() {
  skip_on_cran()
  skip_if(inherits(try(gpu_adapter(), silent = TRUE), "try-error"),
          "no graphics adapter")
}

f32 <- function(x) writeBin(as.numeric(x), raw(), size = 4L, endian = "little")

# A shader with the entry points and bindings the renderer builds its four
# pipelines from; every vertex stage reads the camera, as globe.wgsl does.
shader <- "
struct Camera { a: vec4f, b: vec4f, c: vec4f, d: vec4f, e: vec4f, f: vec4f, g: vec4f };
struct Layer { color: vec4f, params: vec4f, fade: vec4f };
@group(0) @binding(0) var<uniform> camera: Camera;
@group(1) @binding(0) var<uniform> layer: Layer;
@group(1) @binding(1) var<storage, read> values: array<f32>;
@group(1) @binding(2) var<storage, read> ramp: array<vec4f>;
@group(1) @binding(3) var<storage, read> points: array<f32>;
@group(1) @binding(4) var<uniform> grid: vec4f;
@group(1) @binding(6) var words: texture_2d_array<u32>;
@vertex fn vs_mesh(@location(0) solid: vec3f, @location(1) sphere: vec3f,
                   @location(2) item: u32) -> @builtin(position) vec4f {
  return vec4f(solid.xy * camera.a.x, 0.5, 1.0);
}
@fragment fn fs_mesh() -> @location(0) vec4f {
  return vec4f(layer.color.rgb * layer.color.a, layer.color.a) + 0.0 * values[0] * ramp[0];
}
@vertex fn vs_grid(@location(0) solid: vec3f, @location(1) sphere: vec3f,
                   @location(2) face: u32, @location(3) tri: vec2f) -> @builtin(position) vec4f {
  return vec4f(solid.xy * camera.a.x, 0.5, 1.0);
}
@fragment fn fs_grid() -> @location(0) vec4f {
  return grid + 0.0 * ramp[0] * f32(textureLoad(words, vec2u(0u, 0u), 0u, 0).x) * layer.color;
}
@vertex fn vs_line(@builtin(vertex_index) vi: u32, @location(0) start: u32) -> @builtin(position) vec4f {
  return vec4f(points[start] * camera.a.x, 0.0, 0.5, 1.0);
}
@fragment fn fs_line() -> @location(0) vec4f {
  return layer.color;
}
"

test_that("a scene is drawn at its size, straight alpha, rows from the top", {
  skip_without_adapter()
  # One triangle over the top half of the image, half transparent orange.
  pos <- f32(c(-1, 0, 0, 0, 0, 0, 0,
                3, 0, 0, 0, 0, 0, 0,
               -1, 4, 0, 0, 0, 0, 0))
  layer <- list(kind = 1L, count = 3L,
                uniform = f32(c(1, 0.5, 0, 0.5, rep(0, 8))),
                pos = pos, item = writeBin(integer(3), raw(), size = 4L),
                index = writeBin(0:2, raw(), size = 4L),
                values = f32(0), ramp = f32(numeric(4)))
  scene <- list(shader = shader, camera = f32(c(1, rep(0, 111))),
                width = 8L, height = 6L, layers = list(layer))
  img <- render_scene(scene)
  expect_equal(c(img$width, img$height), c(8L, 6L))
  px <- array(as.integer(img$rgba), c(4, 8, 6))
  # 8-bit premultiplied alpha: 0.5 is stored as 127, green as 64 of it.
  expect_lte(max(abs(px[, 4, 1] - c(255, 128, 0, 128))), 1)
  expect_equal(px[, 4, 6], c(0, 0, 0, 0))
  expect_type(gpu_adapter(), "character")
})

test_that("a malformed scene is refused with the renderer's reason", {
  skip_without_adapter()
  scene <- list(shader = shader, camera = f32(1:4), width = 4L, height = 4L,
                layers = list())
  expect_error(render_scene(scene), "112 floats")
  scene$camera <- f32(numeric(112))
  scene$layers <- list(list(kind = 9L, count = 0L))
  expect_error(render_scene(scene), "kind 9")
  scene$layers <- list()
  scene$shader <- "not wgsl"
  expect_error(render_scene(scene), "refused")
  # A refused shader is refused for the same reason every time.
  reason <- function() tryCatch(render_scene(scene), error = conditionMessage)
  expect_match(reason(), "create_shader_module")
  expect_identical(reason(), reason())
})

# An orthographic camera looking down -z at the square from -1 to 1, the
# image `side` pixels wide, the surface folded onto the sphere.
camera_xy <- function(side) {
  f32(c(1, 0, 0, 0,  0, 1, 0, 0,  0, 0, 1, 0,  0, 0, 0, 0,
        0, 0, 1, 1,  side, side, 0, 1,  0, 0, 1, 1,  rep(0, 4), rep(0, 80)))
}

# Points at z, seven floats each: the same place on the solid and the
# sphere, face 0.
at_z <- function(xy, z) {
  f32(as.vector(rbind(xy[, 1], xy[, 2], z, xy[, 1], xy[, 2], z, 0)))
}

layer_uniform <- function(color, width = 0, ramped = FALSE) {
  f32(c(color, 0, width, 0, ramped, rep(0, 4)))
}

square <- cbind(c(-0.5, 0.5, 0.5, -0.5), c(-0.5, -0.5, 0.5, 0.5))

# The corners of an SVG path, one row each.
corners <- function(path) {
  matrix(as.numeric(unlist(regmatches(path, gregexpr("-?[0-9.]+", path)))), ncol = 2, byrow = TRUE)
}

test_that("an SVG drawing joins a layer's triangles and hides what lies behind", {
  ocean <- list(kind = 0L, count = 6L, uniform = layer_uniform(c(0, 0, 1, 1)),
                pos = at_z(square, 0), item = writeBin(integer(4), raw(), size = 4L),
                index = writeBin(c(0L, 1L, 2L, 0L, 2L, 3L), raw(), size = 4L))
  line <- function(z, color) {
    list(kind = 3L, count = 1L, uniform = layer_uniform(color, width = 2),
         points = at_z(rbind(c(-0.9, 0), c(0.9, 0)), z),
         segment = writeBin(0L, raw(), size = 4L))
  }
  scene <- list(camera = camera_xy(100), width = 100L, height = 100L,
                background = f32(c(1, 1, 1, 1)),
                layers = list(ocean, line(-0.5, c(1, 0, 0, 1)), line(0.5, c(0, 1, 0, 0.5))))
  svg <- render_svg(scene)
  expect_match(svg, "^<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"100\" height=\"100\"")
  expect_match(svg, "<rect width=\"100\" height=\"100\" fill=\"#ffffff\"/>", fixed = TRUE)
  # The two triangles are one ring, the outline of the square.
  fill <- regmatches(svg, regexpr("<path d=\"[^\"]*\" fill=\"#0000ff\"/>", svg))
  expect_length(fill, 1L)
  expect_equal(lengths(regmatches(fill, gregexpr("[ML]", fill))), 4L)
  expect_match(fill, "d=\"M25 75L25 25L75 25L75 75Z\"", fixed = TRUE)
  # The red line lies behind the square and is hidden where the square
  # covers it, the green one in front is drawn whole.
  expect_match(svg, "stroke=\"#00ff00\" stroke-opacity=\"0.502\" stroke-width=\"2\"", fixed = TRUE)
  red <- regmatches(svg, regexpr("<path d=\"[^\"]*\"[^>]*stroke=\"#ff0000\"", svg))
  expect_length(red, 1L)
  red_x <- as.numeric(unlist(regmatches(red, gregexpr("(?<=[ML])[-0-9.]+", red, perl = TRUE))))
  expect_equal(sort(red_x), c(5, 25, 75, 95), tolerance = 0.5 / 25)
  green <- regmatches(svg, regexpr("d=\"[^\"]*\"(?=[^>]*#00ff00)", svg, perl = TRUE))
  expect_equal(green, "d=\"M5 50L95 50\"")
})

test_that("an SVG drawing colours cells by value and refuses cells found per pixel", {
  cells <- list(kind = 1L, count = 6L, uniform = layer_uniform(c(0.5, 0.5, 0.5, 1), ramped = TRUE),
                pos = at_z(square, 0), item = writeBin(c(0L, 0L, 0L, 1L), raw(), size = 4L),
                index = writeBin(c(0L, 1L, 2L, 3L, 0L, 2L), raw(), size = 4L),
                values = f32(c(0, -1)), ramp = f32(c(1, 0, 0, 1, 0, 0, 1, 1)))
  scene <- list(camera = camera_xy(100), width = 100L, height = 100L, layers = list(cells))
  svg <- render_svg(scene)
  # Value 0 is the first colour of the ramp; a negative value is missing
  # and takes the layer's colour.
  expect_match(svg, "fill=\"#ff0000\"", fixed = TRUE)
  expect_match(svg, "fill=\"#808080\"", fixed = TRUE)
  expect_no_match(svg, "<rect")
  scene$layers[[1]]$kind <- 2L
  expect_error(render_svg(scene), "found per pixel")
  scene$layers[[1]]$kind <- 7L
  expect_error(render_svg(scene), "kind 7")
  scene$camera <- f32(1:4)
  expect_error(render_svg(scene), "112 floats")
})

test_that("an SVG drawing keeps the shape of curves with points closer than it thins", {
  # A circle of radius 40 pixels, its points 0.013 pixels apart.
  n <- 20000L
  turn <- seq(0, 2 * pi, length.out = n + 1L)
  rim <- cbind(0.8 * cos(turn), 0.8 * sin(turn))
  off_circle <- function(path) {
    xy <- as.numeric(unlist(regmatches(path, gregexpr("[-0-9.]+", path))))
    xy <- matrix(xy, ncol = 2, byrow = TRUE)
    expect_gt(nrow(xy), 20)
    # No kept point lies off the circle, and no chord between two of them
    # cuts more than the thinning allows inside it.
    step <- sqrt(rowSums((xy - xy[c(2:nrow(xy), 1), ])^2))
    c(max(abs(sqrt(rowSums((xy - 50)^2)) - 40)), 40 - sqrt(40^2 - max(step)^2 / 4))
  }
  circle <- list(kind = 3L, count = n, uniform = layer_uniform(c(1, 0, 0, 1), width = 1),
                 points = at_z(rim, 0), segment = writeBin(0:(n - 1L), raw(), size = 4L))
  disc <- list(kind = 1L, count = 3L * n, uniform = layer_uniform(c(0, 0, 1, 1)),
               pos = at_z(rbind(c(0, 0), rim[-1, ]), 0),
               item = writeBin(integer(n + 1L), raw(), size = 4L),
               index = writeBin(as.vector(rbind(0L, 1:n, c(2:n, 1L))), raw(), size = 4L))
  scene <- list(camera = camera_xy(100), width = 100L, height = 100L,
                layers = list(disc, circle))
  svg <- render_svg(scene)
  line <- regmatches(svg, regexpr("(?<=d=\")[^\"]*(?=\" fill=\"none\")", svg, perl = TRUE))
  fill <- regmatches(svg, regexpr("(?<=d=\")[^\"]*(?=\" fill=\"#0000ff\")", svg, perl = TRUE))
  expect_length(line, 1L)
  expect_length(fill, 1L)
  expect_lt(max(off_circle(line)), 0.2)
  expect_lt(max(off_circle(sub("Z$", "", fill))), 0.2)
})

test_that("a scene that cannot be read or held is refused, not the session ended", {
  expect_error(render_svg(list(1)), "scene\\$layers must be a list")
  expect_error(render_svg(list(camera = camera_xy(100), width = 100L, height = 100L,
                               layers = list(list(3L)))),
               "kind must be a single number")
  # An image with nothing opaque in it holds no depths, whatever its size.
  expect_match(render_svg(list(camera = camera_xy(100), width = 4e9, height = 4e9,
                               layers = list())),
               "^<svg [^>]*width=\"4000000000\" height=\"4000000000\"")
})

test_that("an SVG drawing larger than its depth grid hides what lies behind", {
  ocean <- list(kind = 0L, count = 6L, uniform = layer_uniform(c(0, 0, 1, 1)),
                pos = at_z(square, 0), item = writeBin(integer(4), raw(), size = 4L),
                index = writeBin(c(0L, 1L, 2L, 0L, 2L, 3L), raw(), size = 4L))
  behind <- list(kind = 3L, count = 1L, uniform = layer_uniform(c(1, 0, 0, 1), width = 2),
                 points = at_z(rbind(c(-0.9, 0), c(0.9, 0)), -0.5),
                 segment = writeBin(0L, raw(), size = 4L))
  # A depth per pixel is 120 GB at the first size, 48 TB at the second and
  # more than can be addressed at the third.
  for (side in c(1e5, 2e6, 4e9)) {
    taken <- system.time(
      svg <- render_svg(list(camera = camera_xy(side), width = side, height = side,
                             layers = list(ocean, behind)))
    )[["elapsed"]]
    fill <- regmatches(svg, regexpr("(?<=d=\")[^\"]*(?=Z\" fill=\"#0000ff\")", svg, perl = TRUE))
    expect_length(fill, 1L)
    expect_equal(corners(fill) / side,
                 rbind(c(0.25, 0.75), c(0.25, 0.25), c(0.75, 0.25), c(0.75, 0.75)))
    red <- regmatches(svg, regexpr("(?<=d=\")[^\"]*(?=\"[^>]*stroke=\"#ff0000\")", svg, perl = TRUE))
    expect_length(red, 1L)
    # The line is cut where the square begins, to within a cell of the grid,
    # which is 4096 cells wide.
    expect_lt(max(abs(corners(red)[, 1] / side - c(0.05, 0.25, 0.75, 0.95))), 1 / 4096)
    # The line is read once per cell or so, not once per pixel, which at the
    # largest size takes minutes.
    expect_lt(taken, 30)
  }
})

test_that("a line wholly hidden in an SVG drawing leaves no path", {
  ocean <- list(kind = 0L, count = 6L, uniform = layer_uniform(c(0, 0, 1, 1)),
                pos = at_z(square, 0), item = writeBin(integer(4), raw(), size = 4L),
                index = writeBin(c(0L, 1L, 2L, 0L, 2L, 3L), raw(), size = 4L))
  hidden <- list(kind = 3L, count = 1L, uniform = layer_uniform(c(1, 0, 0, 1), width = 2),
                 points = at_z(rbind(c(-0.3, 0), c(0.3, 0)), -0.5),
                 segment = writeBin(0L, raw(), size = 4L))
  svg <- render_svg(list(camera = camera_xy(100), width = 100L, height = 100L,
                         layers = list(ocean, hidden)))
  expect_match(svg, "fill=\"#0000ff\"", fixed = TRUE)
  expect_no_match(svg, "stroke")
})

test_that("an SVG drawing thins only points beside the run that replaces them", {
  drawn <- function(px) {
    xy <- cbind(px[, 1] / 50 - 1, 1 - px[, 2] / 50)
    svg <- render_svg(list(camera = camera_xy(100), width = 100L, height = 100L,
                           layers = list(list(kind = 3L, count = nrow(px) - 1L,
                                              uniform = layer_uniform(c(1, 0, 0, 1), width = 1),
                                              points = at_z(xy, 0),
                                              segment = writeBin(seq_len(nrow(px) - 1L) - 1L, raw(), size = 4L)))))
    corners(regmatches(svg, regexpr("(?<=d=\")[^\"]*(?=\" fill=\"none\")", svg, perl = TRUE)))
  }
  # 0.09 pixels off the run and 0.09 past its end, 0.127 from its last point.
  expect_equal(drawn(rbind(c(10, 50), c(60.09, 50.09), c(60, 50))),
               rbind(c(10, 50), c(60.1, 50.1), c(60, 50)))
  # As far off the run, but beside it.
  expect_equal(drawn(rbind(c(10, 50), c(59, 50.09), c(60, 50))),
               rbind(c(10, 50), c(60, 50)))
})

# A pinhole camera at z = 3 looking down -z, the plane z = 0 seen from -3 to
# 3 across the image, the depths kept from `near` to `far` ahead of it.
camera_eye <- function(side, near = 0.5, far = 10) {
  f32(c(1, 0, 0, 0,  0, 1, 0, 0,  0, 0, 1, 0,  0, 0, 3, 1,
        0, 0, 1, 1,  side, side, near, far,  0, 0, 1, 1,  rep(0, 4), rep(0, 80)))
}

at_xyz <- function(xyz) {
  f32(as.vector(rbind(xyz[, 1], xyz[, 2], xyz[, 3], xyz[, 1], xyz[, 2], xyz[, 3], 0)))
}

# Whether the point (x, y) lies inside the polygon of these corners.
inside <- function(poly, x, y) {
  a <- poly
  b <- poly[c(2:nrow(poly), 1), , drop = FALSE]
  crosses <- (a[, 2] > y) != (b[, 2] > y) &
    x < a[, 1] + (y - a[, 2]) / (b[, 2] - a[, 2]) * (b[, 1] - a[, 1])
  sum(crosses) %% 2 == 1
}

# hexify's shader, which the SVG drawing follows.
globe_shader <- function() {
  skip_without_adapter()
  file <- system.file("wgsl", "globe.wgsl", package = "hexify")
  skip_if(!nzchar(file), "no hexify shader")
  paste(readLines(file, warn = FALSE), collapse = "\n")
}

# A floor under the camera that runs on behind it: two corners three radii
# ahead, the third behind the eye.
floor_scene <- function(kind = 1L) {
  floor <- rbind(c(-0.5, -0.5, 0), c(0.5, -0.5, 0), c(0, -0.5, 4))
  list(camera = camera_eye(100), width = 100L, height = 100L,
       layers = list(list(kind = kind, count = 3L, uniform = layer_uniform(c(0, 0, 1, 1)),
                          pos = at_xyz(floor), item = writeBin(integer(3), raw(), size = 4L),
                          index = writeBin(0:2, raw(), size = 4L),
                          values = f32(0), ramp = f32(numeric(4)))))
}

# Pixels in and out of the floor as the camera sees it: it narrows from the
# near plane, at the bottom of the image, to its far edge at row 58.
floor_px <- rbind(c(50, 95), c(33, 99), c(67, 99), c(50, 80), c(38, 80), c(62, 80), c(50, 60),
                  c(20, 80), c(80, 80), c(34, 80), c(66, 80), c(50, 56), c(28, 99), c(72, 99))
floor_in <- rep(c(TRUE, FALSE), each = 7)

test_that("an SVG drawing cuts a triangle at the near plane", {
  for (kind in 0:1) {
    svg <- render_svg(floor_scene(kind))
    fill <- regmatches(svg, regexpr("(?<=d=\")[^\"]*(?=Z\" fill=\"#0000ff\")", svg, perl = TRUE))
    expect_length(fill, 1L)
    poly <- corners(fill)
    expect_equal(poly[order(poly[, 2], poly[, 1]), ],
                 rbind(c(125 / 3, 175 / 3), c(175 / 3, 175 / 3), c(31.25, 100), c(68.75, 100)),
                 tolerance = 0.06 / 30)
    drawn <- mapply(function(x, y) inside(poly, x - 0.5, y - 0.5), floor_px[, 1], floor_px[, 2])
    expect_equal(drawn, floor_in)
  }
})

test_that("the graphics card cuts the same triangle at the near plane", {
  scene <- c(list(shader = globe_shader()), floor_scene())
  img <- render_scene(scene)
  alpha <- array(as.integer(img$rgba), c(4, 100, 100))[4, , ]
  expect_equal(alpha[floor_px] == 255L, floor_in)
})

test_that("an SVG drawing keeps its lines on the image and ahead of the camera", {
  line <- function(from, to, color) {
    list(kind = 3L, count = 1L, uniform = layer_uniform(color, width = 2),
         points = at_xyz(rbind(from, to)), segment = writeBin(0L, raw(), size = 4L))
  }
  stroke <- function(svg, color) {
    regmatches(svg, regexpr(sprintf("(?<=d=\")[^\"]*(?=\"[^>]*stroke=\"%s\")", color), svg, perl = TRUE))
  }
  # A line that ends just ahead of the eye is cut at the near plane, half a
  # radius ahead of it; one that ends behind the eye is not drawn, as the
  # shader's line stage leaves it out.
  scene <- list(camera = camera_eye(100), width = 100L, height = 100L,
                layers = list(line(c(-0.5, 0, 0), c(0.5, 0, 2.99999), c(1, 0, 0, 1)),
                              line(c(-0.5, 0.2, 0), c(0.5, 0.2, 3.5), c(0, 1, 0, 1))))
  svg <- render_svg(scene)
  expect_equal(corners(stroke(svg, "#ff0000")), rbind(c(125 / 3, 50), c(250 / 3, 50)),
               tolerance = 0.06 / 50)
  expect_length(stroke(svg, "#00ff00"), 0L)
  # A line and a mesh that run off the image end at its sides, the line a
  # stroke's reach outside them.
  wide <- 2 * square
  scene <- list(camera = camera_xy(100), width = 100L, height = 100L,
                layers = list(list(kind = 1L, count = 6L, uniform = layer_uniform(c(0, 0, 1, 1)),
                                   pos = at_z(wide, 0), item = writeBin(integer(4), raw(), size = 4L),
                                   index = writeBin(c(0L, 1L, 2L, 0L, 2L, 3L), raw(), size = 4L)),
                              line(c(-3, 0, 0), c(3, 0, 0), c(1, 0, 0, 1))))
  svg <- render_svg(scene)
  expect_equal(stroke(svg, "#ff0000"), "M-3 50L103 50")
  fill <- corners(regmatches(svg, regexpr("(?<=d=\")[^\"]*(?=Z\" fill=\"#0000ff\")", svg, perl = TRUE)))
  expect_equal(fill[order(fill[, 1], fill[, 2]), ], rbind(c(0, 0), c(0, 100), c(100, 0), c(100, 100)))
})

# A line across the image, rising a tenth of its length, `width` pixels wide.
slanted <- function(width) {
  list(kind = 3L, count = 1L, uniform = layer_uniform(c(1, 0, 0, 1), width = width),
       points = at_z(rbind(c(-0.9, -0.09), c(0.9, 0.09)), 0),
       segment = writeBin(0L, raw(), size = 4L))
}

# The colour a stroke lays down across itself: its width times its opacity.
svg_ink <- function(width) {
  svg <- render_svg(list(camera = camera_xy(100), width = 100L, height = 100L,
                         layers = list(slanted(width))))
  path <- regmatches(svg, regexpr("<path [^>]*>", svg))
  if (!length(path)) return(0)
  opacity <- regmatches(path, regexpr("(?<=stroke-opacity=\")[0-9.]+", path, perl = TRUE))
  as.numeric(regmatches(path, regexpr("(?<=stroke-width=\")[0-9.]+", path, perl = TRUE))) *
    if (length(opacity)) as.numeric(opacity) else 1
}

test_that("an SVG drawing strokes a line under a pixel wide as the shader covers it", {
  stroke <- function(width) {
    svg <- render_svg(list(camera = camera_xy(100), width = 100L, height = 100L,
                           layers = list(slanted(width))))
    regmatches(svg, regexpr("stroke=.*(?=/>)", svg, perl = TRUE))
  }
  expect_match(stroke(2), "stroke=\"#ff0000\" stroke-width=\"2\"", fixed = TRUE)
  expect_match(stroke(1), "stroke=\"#ff0000\" stroke-width=\"1\"", fixed = TRUE)
  # A line of no width still covers half a pixel by half.
  expect_match(stroke(0), "stroke=\"#ff0000\" stroke-opacity=\"0.502\" stroke-width=\"0.5\"", fixed = TRUE)
  expect_match(stroke(0.4), "stroke-width=\"0.7\"", fixed = TRUE)
  expect_length(stroke(-1), 0L)
  expect_lt(max(abs(sapply(c(0, 0.4, 0.8, 1, 2), svg_ink) - c(0.25, 0.49, 0.81, 1, 2))), 0.03)
})

test_that("the graphics card lays down as much of a line as its SVG stroke", {
  shader <- globe_shader()
  gpu_ink <- function(width) {
    img <- render_scene(list(shader = shader, camera = camera_xy(100), width = 100L, height = 100L,
                             layers = list(slanted(width))))
    alpha <- array(as.integer(img$rgba), c(4, 100, 100))[4, , ]
    # Alpha summed down the columns clear of the line's ends, read across
    # the line instead of down the image.
    mean(rowSums(alpha[21:80, ])) / 255 * cos(atan(0.1))
  }
  for (width in c(0, 0.4, 0.8, 1, 2)) {
    expect_lt(abs(gpu_ink(width) - svg_ink(width)), 0.05)
  }
})
