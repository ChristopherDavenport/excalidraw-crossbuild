package excalidraw.crossbuild

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.util.Base64
import org.json.JSONObject
import uniffi.excalidraw_crossbuild_ffi.ExcalidrawDocument
import java.util.concurrent.ConcurrentHashMap

/** Bitmaps for display-list `Image` primitives, by file id. */
fun interface ImageSource {
    fun bitmap(fileId: String): Bitmap?
}

/**
 * Decodes the images of a scene's `files` map (`{id: {mimeType, dataURL}}`)
 * on first use.
 *
 * Use [SceneImages.fromDocument] to read a document's files as they are
 * needed, or [SceneImages.fromSceneJson] for a saved scene. Raster formats
 * BitmapFactory knows (PNG, JPEG, WebP, GIF first frame, ...) are decoded;
 * SVG images return null (Android has no SVG decoder), and the renderer
 * leaves their area empty.
 */
class SceneImages(private val dataUrls: Map<String, String>) : ImageSource {
    private val decoded = ConcurrentHashMap<String, Any>()
    private val none = Any()

    override fun bitmap(fileId: String): Bitmap? =
        decoded.getOrPut(fileId) { decode(dataUrls[fileId]) ?: none } as? Bitmap

    companion object {
        /**
         * The images of [doc]'s files, decoded from [ExcalidrawDocument.fileBytes]
         * on first use. Files added later are found too; a file id's data never
         * changes, so decoded bitmaps stay valid.
         */
        fun fromDocument(doc: ExcalidrawDocument): ImageSource {
            val decoded = ConcurrentHashMap<String, Any>()
            val none = Any()
            return ImageSource { fileId ->
                decoded.getOrPut(fileId) {
                    val mime = doc.fileData(fileId)?.mimeType
                    val bytes = doc.fileBytes(fileId)
                    if (mime == null || mime.startsWith("image/svg") || bytes == null) {
                        none
                    } else {
                        BitmapFactory.decodeByteArray(bytes, 0, bytes.size) ?: none
                    }
                } as? Bitmap
            }
        }

        fun fromSceneJson(sceneJson: String): SceneImages {
            val files = JSONObject(sceneJson).optJSONObject("files") ?: return SceneImages(emptyMap())
            val map = HashMap<String, String>()
            for (key in files.keys()) {
                val url = files.optJSONObject(key)?.optString("dataURL").orEmpty()
                if (url.isNotEmpty()) map[key] = url
            }
            return SceneImages(map)
        }

        /** A bitmap from a `data:` URL, or null if it is not a raster image. */
        fun decode(dataUrl: String?): Bitmap? {
            if (dataUrl == null || !dataUrl.startsWith("data:")) return null
            val comma = dataUrl.indexOf(',')
            if (comma < 0) return null
            val header = dataUrl.substring(5, comma)
            if (header.startsWith("image/svg")) return null
            val bytes = if (header.endsWith(";base64")) {
                try {
                    Base64.decode(dataUrl.substring(comma + 1), Base64.DEFAULT)
                } catch (e: IllegalArgumentException) {
                    return null
                }
            } else {
                java.net.URLDecoder.decode(dataUrl.substring(comma + 1), "UTF-8").toByteArray(Charsets.ISO_8859_1)
            }
            return BitmapFactory.decodeByteArray(bytes, 0, bytes.size)
        }
    }
}
