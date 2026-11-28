import Testing

// The recorder's energy at the values the rule pins: silence, a frame at full scale, a frame of ±104 just past SPEECH_MIN,
// and sums of squares of 2,399 and 2,400, rounded down to 0 and 1.
@Test func aFramesEnergyIsTheSumOfItsSquaresOver2400RoundedDown() {
  func frame(_ runs: (Int16, Int)...) -> [Int16] { runs.flatMap { [Int16](repeating: $0.0, count: $0.1) } }
  let energies = [
    frame((0, 2_400)), frame((-32_768, 2_400)), frame((104, 1_200), (-104, 1_200)), frame((1, 2_399), (0, 1)), frame((1, 1_200), (-1, 1_200)),
  ].map { pauseEnergy(of: $0) }
  #expect(energies == [0, 1_073_741_824, 10_816, 0, 1])
}
