package excalidraw.crossbuild

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import java.io.ByteArrayOutputStream
import uniffi.excalidraw_crossbuild_ffi.CanvasExport
import uniffi.excalidraw_crossbuild_ffi.ExcalidrawDocument

/**
 * PNG export as excalidraw.com's "Export image" → PNG: the document lays the
 * image out ([ExcalidrawDocument.exportCanvas], upstream's `exportToCanvas`),
 * this paints it with [ExcalidrawCanvasRenderer] and encodes it, and with
 * `embedScene` the scene is embedded so the PNG opens again as a drawing
 * (`.excalidraw.png`, [ExcalidrawDocument.embedSceneInPng]).
 */
object ExcalidrawPngExport {
    /**
     * Paints [export] into a new ARGB bitmap of `export.width` × `export.height`
     * pixels, following the steps in crates/excalidraw-crossbuild-ffi/src/export.rs.
     * Areas without background stay transparent.
     */
    fun render(export: CanvasExport, renderer: ExcalidrawCanvasRenderer): Bitmap {
        val bitmap = Bitmap.createBitmap(export.width.toInt(), export.height.toInt(), Bitmap.Config.ARGB_8888)
        val canvas = Canvas(bitmap)
        val scale = export.scale.toFloat()
        canvas.scale(scale, scale)
        export.background?.let { background ->
            val paint = Paint().apply {
                style = Paint.Style.FILL
                // an invalid color falls back to white, as on the web
                color = CssColor.parse(background, 0xFFFFFFFF.toInt())
            }
            canvas.drawRect(0f, 0f, export.width.toFloat() / scale, export.height.toFloat() / scale, paint)
        }
        canvas.translate(export.scrollX.toFloat(), export.scrollY.toFloat())
        export.clip?.let {
            canvas.clipRect(it.x.toFloat(), it.y.toFloat(), (it.x + it.width).toFloat(), (it.y + it.height).toFloat())
        }
        renderer.draw(canvas, export.displayList, drawBackground = false)
        return bitmap
    }

    /**
     * The scene of [doc] as PNG bytes. [configJson] takes the export options
     * of [ExcalidrawDocument.exportSvg] (`scale`, `padding`, `theme`,
     * `canvasBackgroundColor`, ...); [embedScene] embeds the scene. Images
     * are drawn from [images], by default the document's own files.
     */
    fun export(
        doc: ExcalidrawDocument,
        fonts: ExcalidrawFonts,
        configJson: String? = null,
        embedScene: Boolean = false,
        images: ImageSource? = null,
    ): ByteArray {
        val layout = doc.exportCanvas(configJson)
        val renderer = ExcalidrawCanvasRenderer(fonts, images ?: SceneImages.fromDocument(doc))
        val bitmap = render(layout, renderer)
        val png = try {
            ByteArrayOutputStream().use { out ->
                bitmap.compress(Bitmap.CompressFormat.PNG, 100, out)
                out.toByteArray()
            }
        } finally {
            bitmap.recycle()
        }
        return if (embedScene) doc.embedSceneInPng(png) else png
    }
}
