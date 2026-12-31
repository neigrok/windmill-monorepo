package works.windmill.system

// What Google's services say of a key that they made, exactly as it is, and whether they keep it in the cloud too.
class MadeKey(val answer: String, val isInCloud: Boolean)

// The one key that Google's services hold for this app, and carry to its person's next phone. Nothing of it is shown to anybody.
interface PhoneKeys {
    // The key that they made by this request, in the place of the one before. None where they made none, and then the one before stays.
    suspend fun make(request: String): MadeKey?

    // What the key that is here signed by this request, or none.
    suspend fun sign(request: String): String?

    // Whether no key is here any more.
    suspend fun forget(): Boolean
}
