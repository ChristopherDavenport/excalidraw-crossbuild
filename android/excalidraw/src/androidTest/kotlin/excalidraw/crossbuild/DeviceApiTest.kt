package excalidraw.crossbuild

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import excalidraw.crossbuild.test.ApiScenarios
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.excalidraw_crossbuild_ffi.ExcalidrawDocument

/** The api.rs scenarios on the device: JNA loads libexcalidraw_crossbuild_ffi.so for the device ABI. */
@RunWith(AndroidJUnit4::class)
class DeviceApiTest : ApiScenarios() {
    private val assets = InstrumentationRegistry.getInstrumentation().context.assets

    override fun data(path: String): ByteArray = assets.open("testdata/$path").use { it.readBytes() }

    override fun dataDir(path: String): List<String> = assets.list("testdata/$path")!!.sorted()

    @Test
    fun loadsTheLibraryForThisAbi() {
        val abi = android.os.Build.SUPPORTED_ABIS.first()
        val doc = ExcalidrawDocument.newEmpty()
        doc.createElement("rectangle", """{"x":0,"y":0,"width":1,"height":1}""")
        assertEquals(1, doc.elementIds().size)
        assertTrue(abi, abi.isNotEmpty())
        android.util.Log.i("ExcalidrawTest", "libexcalidraw_crossbuild_ffi loaded through JNA on $abi")
    }
}
