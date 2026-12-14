package works.windmill.sync.modelserver

import works.windmill.sync.core.AccountID
import works.windmill.sync.core.Json

// What a request carries beside its body, which every endpoint checks before it: the registry version, and the
// credentials, read from its header fields as received, every occurrence kept in order.

// Why a server refuses the registry version a request carries, its code the error it answers.
enum class VersionRefusal(val code: String) {
    // 400: no version, or one that is not a JSON integer within the safe-integer range.
    Malformed("malformed"),
    // 426: a version below the server's minSchema, a negative one included.
    UpgradeRequired("upgrade-required");

    companion object {
        private val JSON_INTEGER = Regex("-?(0|[1-9][0-9]*)")

        // The refusal of `version`, its carrier's text as the HTTP framework presents it (null when the request carries
        // none); null for a version the server serves. `06`, `+6` and ` 6` are malformed, and `-0` is zero.
        fun check(version: String?, minSchema: Long): VersionRefusal? {
            val schema = version?.takeIf(JSON_INTEGER::matches)?.toLongOrNull()?.takeIf { it in -Json.MAX_SAFE_INTEGER..Json.MAX_SAFE_INTEGER }
                ?: return Malformed
            if (schema < minSchema) return UpgradeRequired
            return null
        }
    }
}

sealed interface Credential {
    data object Absent : Credential
    data object Unresolved : Credential
    data class Account(val id: String) : Credential
    val account: String? get() = (this as? Account)?.id
    val fails get() = this == Unresolved || account?.let { !AccountID.isWellFormed(it) } == true
    companion object {
        fun resolve(headers: List<Pair<String, String>>, sessions: Map<String, String>): Credential {
            val sent = mutableListOf<Pair<String, String?>>()
            for ((name, value) in headers) when (asciiLower(name)) {
                "authorization" -> sent.add("authorization" to BEARER.matchEntire(value.trim(' ', '\t'))?.groupValues?.get(1))
                "cookie" -> for (piece in value.split(';')) {
                    val key = piece.substringBefore('=').trim(' ', '\t')
                    if (key == "wm_session") sent.add("cookie" to if ('=' in piece) piece.substringAfter('=').trim(' ', '\t').takeIf { it.isNotEmpty() } else null)
                }
            }
            if (sent.isEmpty()) return Absent
            if (sent.map { it.first }.distinct().size != sent.size) return Unresolved
            val accounts = sent.map { it.second?.let(sessions::get) }
            val account = accounts.first() ?: return Unresolved
            return if (accounts.all { it == account }) Account(account) else Unresolved
        }
        // `Bearer <token>`: the scheme in any ASCII case, one space, and an RFC 6750 b64token.
        private val BEARER = Regex("[Bb][Ee][Aa][Rr][Ee][Rr] ([A-Za-z0-9\\-._~+/]+=*)")
        private fun asciiLower(value: String) = value.map { if (it in 'A'..'Z') it + 32 else it }.joinToString("")
    }
}
