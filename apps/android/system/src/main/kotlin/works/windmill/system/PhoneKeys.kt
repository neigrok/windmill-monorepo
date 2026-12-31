package works.windmill.system

// What Google's services say of a key that they made, exactly as it is, and whether they keep it in the cloud too.
class MadeKey(val answer: String, val isInCloud: Boolean)

// What came of asking the key that is here to sign.
sealed interface KeySigning {
    class Signed(val answer: String) : KeySigning

    // No key is here, or nothing on this phone signs by one.
    data object Nothing : KeySigning

    // Google's services have yet to fetch the part that holds keys, as on a phone that is minutes old. A key may be here all the same.
    data object NotYet : KeySigning
}

// The one key that Google's services hold for this app, and carry to its person's next phone. Nothing of it is shown to anybody.
interface PhoneKeys {
    // The key that they made by this request, in the place of the one before. None where they made none, and then the one before stays.
    suspend fun make(request: String): MadeKey?

    // By this request exactly as it is, whosever key it is.
    suspend fun sign(request: String): KeySigning

    // Whether no key is here any more.
    suspend fun forget(): Boolean
}
