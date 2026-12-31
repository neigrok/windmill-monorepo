package works.windmill.app

import works.windmill.system.Credential
import works.windmill.system.Network
import works.windmill.system.ServiceAnswer
import works.windmill.system.ServiceRequest
import works.windmill.system.ServiceSocket

// A network that answers each call as it is told to, one after another, and holds what was asked.
class PlayedAnswers(private vararg val answers: ServiceAnswer?) : Network {
    val asked = mutableListOf<String>()

    override suspend fun send(request: ServiceRequest): ServiceAnswer? {
        asked += "${request.method} ${request.path} ${request.credential?.token} ${request.body}"
        return answers[asked.size - 1]
    }

    override suspend fun open(path: String, credential: Credential): ServiceSocket? = null
}
