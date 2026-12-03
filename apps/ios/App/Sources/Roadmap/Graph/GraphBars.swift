import SwiftUI

extension RoadmapModel: GraphRoom {}

// The Graph's band slot holding the selected step (Roadmap · iOS 04.2; the kit's Step bar, Selected): the step's state
// symbol in its kind's colour, its name, and the way to its page.
struct GraphStepBar: View {
  let roadmap: RoadmapModel
  let row: RoadmapModel.Row

  var body: some View {
    NavigationLink(value: roadmap.stacked(.step(row.id, by: .graph))) {
      HStack(spacing: 10) {
        Image(systemName: row.card.column.symbol).imageScale(.large).foregroundStyle(RoadmapPalette.kind(row.step.color))
          .accessibilityLabel(row.colour ?? "").accessibilityHidden(row.colour == nil)
        Text(row.name).font(.body.weight(.semibold)).foregroundStyle(RoadmapPalette.ink).lineLimit(1)
          .frame(maxWidth: .infinity, alignment: .leading)
        DoorChevron(room: .roadmap)
      }
    }.buttonStyle(RoomSecondaryStyle(room: .roadmap)).buttonBorderShape(.capsule).controlSize(.large)
      .padding(.horizontal, RoomSpace.inset).padding(.bottom, RoomSpace.related)
      .accessibilityElement(children: .combine).accessibilityIdentifier("roadmap-graph-step")
  }
}

// The Graph's band slot with no step selected (Roadmap · iOS 04.1, 04.3; the kit's Step bar, Next): *Next* and the first
// Up next step, over a menu of every Up next step in Roadmap Order under their count. A step picked is selected and
// brought to the centre of the canvas.
struct GraphNextBar: View {
  let roadmap: RoadmapModel
  // The Up next steps in Roadmap Order, the first of which the bar names.
  let rows: [RoadmapModel.Row]

  var body: some View {
    glass(Menu {
      Section {
        ForEach(rows) { row in
          Button { roadmap.pick(row) } label: {
            // A menu draws a template symbol in its own ink, so the kind's colour is the image's own.
            Label { Text(row.name) } icon: {
              Image(uiImage: (UIImage(systemName: row.card.column.symbol) ?? UIImage())
                .withTintColor(UIColor(RoadmapPalette.kind(row.step.color)), renderingMode: .alwaysOriginal))
            }
          }
        }
      } header: {
        Text(String(localized: "\(rows.count) up next", locale: .app, comment: "The title of Next's menu on the Graph: how many steps are Up next"))
          .onAppear { roadmap.nextOpened() }
      }
    } label: {
      HStack(spacing: 10) {
        Text(String(localized: "roadmap.graph.next", defaultValue: "Next",
                    comment: "The Graph's bar, before the name of the first Up next step: the step to take next"))
          .font(.subheadline.weight(.semibold)).foregroundStyle(RoadmapPalette.inkDim)
        Text(rows.first?.name ?? "").font(.body.weight(.semibold)).foregroundStyle(RoadmapPalette.ink).lineLimit(1)
          .frame(maxWidth: .infinity, alignment: .leading)
        Image(systemName: "chevron.up.chevron.down").imageScale(.small).foregroundStyle(RoadmapPalette.inkDim)
      }
    }.menuOrder(.fixed)).buttonBorderShape(.capsule).controlSize(.large).tint(RoadmapPalette.ink)
      .padding(.horizontal, RoomSpace.inset).padding(.bottom, RoomSpace.related)
      .accessibilityIdentifier("roadmap-graph-next")
  }

  // The system's regular glass, bordered before iOS 26, as the selected step's bar wears it.
  @ViewBuilder func glass(_ menu: some View) -> some View {
    if #available(iOS 26.0, *) { menu.buttonStyle(.glass) }
    else { menu.buttonStyle(.bordered) }
  }
}
