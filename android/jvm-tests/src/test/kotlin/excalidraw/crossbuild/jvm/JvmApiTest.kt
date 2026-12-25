package excalidraw.crossbuild.jvm

import excalidraw.crossbuild.test.ApiScenarios
import java.io.File

/** api.rs scenarios on the host JVM, through JNA and the host build. */
class JvmApiTest : ApiScenarios() {
    private val root = File(System.getProperty("excalidraw.testData") ?: error("excalidraw.testData not set"))

    override fun data(path: String): ByteArray = File(root, path).readBytes()

    override fun dataDir(path: String): List<String> =
        File(root, path).list()!!.sorted()
}
