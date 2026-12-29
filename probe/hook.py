# hook.py: puts the reader into the app it stands in (apps/ios/App); every place it needs is there once, or it stops
from pathlib import Path


def edit(path, *changes):
    file = Path(path); text = file.read_text()
    for was, now in changes:
        assert text.count(was) == 1, (path, was, text.count(was))
        text = text.replace(was, now)
    file.write_text(text)


edit('Sources/WindmillApp.swift',
     ("    if settings.automated { UIView.setAnimationsEnabled(false) }\n", "    if settings.automated { UIView.setAnimationsEnabled(false) }\n    LogReader.begin()\n"))
edit('Sources/Gym/GymRoom.swift', ("LogTab(gym: gym).modifier(HeldFoot())", "LogTab(gym: gym).modifier(HeldFoot(told: true))"))
edit('Sources/Gym/Components/GymChrome.swift',
     ("  @State var foot = Foot()\n", "  var told = false\n  @State var foot = Foot()\n"),
     (".onDisappear { hold = Hold(margin: foot.inset, until: foot.inset); touched = nil }",
      ".onDisappear { hold = Hold(margin: foot.inset, until: foot.inset); touched = nil; if told { LogReader.log(\"set-leaving\", foot.inset) } }"),
     ("action: { foot.bar = $0 }", "action: { foot.bar = $0; if told { LogReader.log(\"bar\", $0) } }"),
     ("if let hold, inset >= hold.until { self.hold = nil }",
      "if let hold, inset >= hold.until { self.hold = nil; if told { LogReader.log(\"taken-up\", hold.margin) } }"),
     (".onScrollPhaseChange { _, phase in\n", ".onScrollPhaseChange { _, phase in\n        if told { LogReader.log(\"phase-\\(phase)\") }\n"),
     ("          hold = nil\n          touched = touched ?? foot\n",
      "          if told, let hold { LogReader.log(\"dropped\", hold.margin) }\n          hold = nil\n          touched = touched ?? foot\n"),
     ("{ hold = Hold(margin: grown, until: foot.inset + grown) }",
      "{ hold = Hold(margin: grown, until: foot.inset + grown); if told { LogReader.log(\"set\", grown) } }"))
