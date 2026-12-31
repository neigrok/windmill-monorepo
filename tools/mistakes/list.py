from mistakes import Gradle, Mistake

APP = Gradle(":app:testProbeUnitTest", minutes=6)
KEEPER = APP.only("RestoreKeyKeeperTest")

K = "apps/android/app/src/main/kotlin/works/windmill/app/account/RestoreKeyKeeper.kt"

MISTAKES = [
    Mistake("a network that came back meanwhile is forgotten as the call fails", ((K, "                networkBack.tryReceive()\n                goOn()\n", "                goOn()\n                networkBack.tryReceive()\n"),), KEEPER, (APP,)),
    Mistake("the network has a key made again that the service has answered", ((K, "if (isUnreached) networkBack.onReceive", "networkBack.onReceive"),), KEEPER, (APP,)),
]
