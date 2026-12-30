package works.windmill.system

// A browser over the app, on a page of our own that leads on to another's. It comes back by a link that opens the app.
fun interface BrowserWalk {
    // Whether a browser took the path.
    suspend fun open(path: String): Boolean
}
