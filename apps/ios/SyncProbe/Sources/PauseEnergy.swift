// A frame's energy for the pause recorder: the sum of its samples' squares divided by 2,400, rounded down. The journal
// domain's `PauseRule.energy` is the rule's truth (journal-talk.md §5.2); the probe keeps this copy because its layering
// row admits no domain, and its test holds it to the rule's pinned values.
func pauseEnergy(of samples: [Int16]) -> Int { samples.reduce(0) { $0 + Int($1) * Int($1) } / 2_400 }
