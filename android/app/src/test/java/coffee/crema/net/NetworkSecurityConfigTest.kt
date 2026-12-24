package coffee.crema.net

import org.w3c.dom.Element
import java.io.File
import javax.xml.parsers.DocumentBuilderFactory
import kotlin.test.Test
import kotlin.test.assertEquals

/**
 * The shipped app trusts Android's system CAs and no other: a CA of its own,
 * or a user-installed one, could read all of its https traffic (#827).
 */
class NetworkSecurityConfigTest {
    @Test fun `only the system CAs are trusted`() {
        val xml = DocumentBuilderFactory.newInstance().newDocumentBuilder().parse(File("src/main/res/xml/network_security_config.xml"))
        fun all(tag: String) = xml.getElementsByTagName(tag).let { n -> List(n.length) { n.item(it) as Element } }
        assertEquals(listOf("system"), all("certificates").map { it.getAttribute("src") })
        // One rule for every host, with nothing looser for a debug build beside it.
        assertEquals(listOf("base-config"), all("trust-anchors").map { it.parentNode.nodeName })
        assertEquals(0, all("domain-config").size + all("debug-overrides").size)
    }
}
