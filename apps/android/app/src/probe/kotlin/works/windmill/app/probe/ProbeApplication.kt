package works.windmill.app.probe

import java.io.File
import works.windmill.app.BuildConfig
import works.windmill.app.WindmillApplication
import works.windmill.app.ai.ProductCoach
import works.windmill.core.ProbeCoach
import works.windmill.system.OkHttpNetwork

// The app over the services of the machine it hangs on, with one Coach more, of a product that is a file: what an earlier process left of it is taken up as any other's.
class ProbeApplication : WindmillApplication(OkHttpNetwork.withoutTls(BuildConfig.SERVICES)) {
    override fun coaches() = super.coaches() + ProductCoach { device, account -> coach(account).takeUp(device, account) }

    // Each person has a chat of their own.
    fun coach(account: String?): ProbeCoach {
        val folder = File(filesDir, "probe-coach/${account ?: "phone"}")
        folder.mkdirs()

        return ProbeCoach(folder.path)
    }
}
