package com.toolin.app

import com.toolin.app.data.ws.CodexHistory
import com.toolin.app.data.ws.WorkspaceLink
import com.toolin.app.ui.MessageBlock
import com.toolin.app.ui.messageBlocks
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class CodexConversationTest {
    @Test fun mobileSendIsAdvertisedSeparatelyFromHistoryAndConnectivity() {
        val base = JSONObject("""{"status":"online","workspace_id":"workspace","features":["codex.history"]}""")
        assertTrue(WorkspaceLink.parse(base)!!.codexHistory)
        assertFalse(WorkspaceLink.parse(base)!!.codexCompose)
        val available = JSONObject("""{"status":"online","workspace_id":"workspace","features":["codex.history","codex.compose"],"api_provider":"fixture.test"}""")
        assertTrue(WorkspaceLink.parse(available)!!.codexCompose)
        assertEquals("fixture.test", WorkspaceLink.parse(available)!!.apiProvider)
        assertNull(WorkspaceLink.parse(available.put("status", "offline")))
    }

    @Test fun onlyTheAcceptedJobCanUpdateTheComposerAndItsReplies() {
        val payload = JSONObject("""{"run_id":"r1","session_id":null,"status":"running","messages":[{"id":"m1","role":"codex","text":"Reply"},{"id":"m2","role":"user","text":"Prompt"}]}""")
        assertNull(CodexHistory.parseRun(payload, "r2"))
        val actual = CodexHistory.parseRun(payload, "r1")!!
        assertTrue(actual.active)
        assertNull(actual.session)
        assertEquals(listOf("Reply"), actual.replies.map { it.text })
        assertFalse(CodexHistory.parseRun(payload.put("status", "success"), "r1")!!.active)
    }

    @Test fun messagesPreserveHeadingCodeAndTableBlocks() {
        val blocks = messageBlocks("## Summary\n\n```sh\necho sample\n```\n\n| Name | Value |\n| --- | --- |\n| status | ok |\n\nDone.")
        assertEquals(MessageBlock.Heading("Summary"), blocks[0])
        assertEquals(MessageBlock.Code("sh", "echo sample"), blocks[1])
        assertEquals(MessageBlock.Table(listOf(listOf("Name", "Value"), listOf("status", "ok"))), blocks[2])
        assertEquals(MessageBlock.Paragraph("Done."), blocks[3])
    }
}
