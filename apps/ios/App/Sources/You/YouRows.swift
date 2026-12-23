import SwiftUI

// You's two leading rows, the person's and Windmill One's: a round picture of one size, a name, and one line under it that
// cross-fades as it changes. At the accessibility text sizes the picture goes, so the words have the row's whole width.
struct PortraitRow<Portrait: View, Line: View>: View {
  let title: String
  @ViewBuilder let portrait: () -> Portrait
  @ViewBuilder let line: () -> Line
  @Environment(\.dynamicTypeSize) private var typeSize

  var body: some View {
    HStack(spacing: 14) {
      if !typeSize.isAccessibilitySize { portrait().frame(width: 52, height: 52).accessibilityHidden(true) }
      VStack(alignment: .leading, spacing: 3) {
        Text(title).font(ShellType.action).foregroundStyle(ShellPalette.ink)
        line().font(ShellType.subheadline).foregroundStyle(ShellPalette.inkDim)
      }.contentTransition(.opacity)
        // The row's line starts under the words, not under the letter a portrait may draw.
        .alignmentGuide(.listRowSeparatorLeading) { $0[.leading] }
    }.padding(.vertical, 4)
  }
}

// A row of You that opens a page, with what stands behind it as its value: the longest of `values` that fits beside the name
// on one line, else the longest that fits under it, the last of them on as many lines as it takes. At the accessibility text
// sizes a value always stands under the name.
struct SettingRow: View {
  let title: LocalizedStringResource
  let values: [String]
  @Environment(\.dynamicTypeSize) private var typeSize

  var body: some View {
    Group {
      if typeSize.isAccessibilitySize {
        stacked
      } else {
        ViewThatFits(in: .horizontal) {
          ForEach(values, id: \.self) { value in
            HStack(spacing: RoomSpace.related) {
              name.fixedSize()
              Spacer(minLength: 0)
              Text(value).foregroundStyle(ShellPalette.inkDim).fixedSize()
            }
          }
          stacked
        }
      }
    }.roomMotion(values)
  }

  private var name: some View { Text(title).foregroundStyle(ShellPalette.ink) }

  private var stacked: some View {
    VStack(alignment: .leading, spacing: 3) {
      name
      if let last = values.last {
        ViewThatFits(in: .horizontal) {
          ForEach(values, id: \.self) { Text($0).fixedSize() }
          Text(last)
        }.foregroundStyle(ShellPalette.inkDim)
      }
    }
  }
}

// Appearance, a menu of its choices. The system's row insets a value that stands under its name, so at the accessibility text
// sizes the row is drawn here, both on one edge.
struct AppearanceRow: View {
  let model: AppModel
  @Environment(\.dynamicTypeSize) private var typeSize

  var body: some View {
    let choices = Picker(selection: Binding(get: { model.appearance }, set: { model.chooseAppearance($0) })) {
      ForEach(AppModel.Appearance.allCases, id: \.self) { Text($0.title).tag($0) }
    } label: {
      Text("Appearance").foregroundStyle(ShellPalette.ink)
    }

    if typeSize.isAccessibilitySize {
      Menu { choices.pickerStyle(.inline) } label: {
        VStack(alignment: .leading, spacing: 3) {
          Text("Appearance").foregroundStyle(ShellPalette.ink)
          HStack(spacing: RoomSpace.related) {
            Text(model.appearance.title)
            Image(systemName: "chevron.up.chevron.down").imageScale(.small)
          }.foregroundStyle(ShellPalette.inkDim)
        }.frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
      }.accessibilityLabel("Appearance").accessibilityValue(Text(model.appearance.title))
    } else {
      choices.pickerStyle(.menu).tint(ShellPalette.inkDim)
    }
  }
}
