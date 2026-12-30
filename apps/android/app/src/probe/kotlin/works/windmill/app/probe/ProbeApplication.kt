package works.windmill.app.probe

import works.windmill.app.BuildConfig
import works.windmill.app.WindmillApplication
import works.windmill.system.OkHttpNetwork

// The app over the services of the machine it hangs on.
class ProbeApplication : WindmillApplication(OkHttpNetwork.withoutTls(BuildConfig.SERVICES))
