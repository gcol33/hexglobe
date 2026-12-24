#' @useDynLib hexglobe, .registration = TRUE
#' @keywords internal
"_PACKAGE"

#' Draw a globe scene
#'
#' Draws a scene on the graphics card, offscreen, with the shader and the
#' pipelines of the 'hexify' globe widget. Scenes are built by 'hexify' from
#' a globe widget; \code{hexify::hex_globe_png()} is the usual way in.
#'
#' A scene is a list of
#' \describe{
#'   \item{shader}{the WGSL source, one string;}
#'   \item{camera}{the camera uniform, 112 32-bit floats as a raw vector;}
#'   \item{width, height}{the image size in pixels;}
#'   \item{background}{optional, the colour behind the globe as four 32-bit
#'     floats (red, green, blue, alpha from 0 to 1) in a raw vector; without
#'     it the background is clear;}
#'   \item{layers}{the layers in drawing order, each a list with \code{kind}
#'     (0 an opaque mesh, 1 a blended mesh coloured by value, 2 the cells of
#'     an ISEA grid, 3 polylines), \code{count} (indices of a mesh, segments
#'     of a polyline), and its buffers as raw vectors: \code{uniform},
#'     \code{pos}, \code{item}, \code{tri}, \code{index}, \code{values},
#'     \code{ramp}, \code{grid}, \code{points}, \code{segment}; and
#'     \code{textures}, the textures bound beside them, each a list of
#'     \code{binding}, \code{format} (\code{"r32uint"} or
#'     \code{"rg32uint"}), \code{dimension} (\code{"2d"} or
#'     \code{"2d-array"}), \code{size} (width, height and layers) and
#'     \code{data}, its texels row by row and layer by layer as a raw
#'     vector.}
#' }
#'
#' @param scene A scene, as above.
#'
#' @return An image: a list of \code{rgba}, the pixels as a raw vector of
#'   red, green, blue and alpha bytes, row by row from the top, alpha not
#'   premultiplied, and \code{width} and \code{height}.
#'
#' @export
render_scene <- function(scene) {
  image(.Call(C_render, scene))
}

#' Draw a globe scene as an SVG drawing
#'
#' Draws a scene as vector paths on the CPU, with no graphics card: every
#' point is placed and projected as the shader's vertex stages place it, the
#' opaque meshes hide what lies behind them as the depth test does, and each
#' layer becomes one path per colour, its triangles joined into the outline
#' of their union, and its lines joined into polylines.
#' \code{hexify::hex_globe_svg()} is the usual way in.
#'
#' The scene is the one \code{\link{render_scene}} draws, with one
#' difference: the cells of an ISEA grid, which the graphics card finds per
#' pixel (layer kind 2), are given as a mesh coloured by value (kind 1) and
#' their borders as polylines (kind 3). The shader is not read and may be
#' left out. Lines are as wide as on the graphics card, and fade out where
#' the cells they bound shrink below a few pixels in the same way; a line
#' under a pixel wide is drawn as the shader covers it, wider and fainter
#' (half its width and half a pixel wide, at that opacity).
#'
#' Meshes and lines are cut to the image and to the depths the camera keeps,
#' as the graphics card cuts them, so that a view from close by draws what
#' is ahead of its near plane and no path runs far off the image. What the
#' opaque meshes hide is found at the image's pixels, and for an image of
#' more than 4096 by 4096 pixels on a grid of that many cells over it, so
#' that a drawing can be written at any size.
#'
#' @inheritParams render_scene
#'
#' @return The SVG file's text, one string.
#'
#' @export
render_svg <- function(scene) {
  .Call(C_render_svg, scene)
}

#' The graphics adapter scenes are drawn on
#'
#' The adapter is picked once per session, preferring a discrete graphics
#' card. The environment variables \code{WGPU_POWER_PREF} (\code{"low"} or
#' \code{"high"}) and \code{WGPU_BACKEND} (such as \code{"dx12"},
#' \code{"vulkan"} or \code{"metal"}), set before the first scene is drawn,
#' choose another.
#'
#' @return The adapter's name and graphics backend, one string.
#' @export
gpu_adapter <- function() {
  .Call(C_adapter)
}

#' Write an image as a PNG file
#'
#' @param image An image from \code{\link{render_scene}} or
#'   \code{\link{read_png}}.
#' @param file Path of the PNG file to write.
#'
#' @return \code{file}, invisibly.
#' @export
write_png <- function(image, file) {
  png <- .Call(C_png_encode, image$rgba, image$width, image$height)
  writeBin(png$bytes, file)
  invisible(file)
}

#' Read a PNG file
#'
#' @param file Path of an 8-bit PNG file.
#'
#' @return An image, as from \code{\link{render_scene}}.
#' @export
read_png <- function(file) {
  image(.Call(C_png_decode, readBin(file, "raw", file.size(file))))
}

image <- function(x) {
  list(rgba = x$bytes, width = x$width, height = x$height)
}
