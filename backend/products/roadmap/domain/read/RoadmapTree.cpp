#include "products/roadmap/domain/read/RoadmapTree.h"

#include <algorithm>
#include <set>
#include <stdexcept>
#include <string_view>

namespace wm::roadmap::read {

namespace {

template <typename Record>
bool authoredBefore(const Record& a, const Record& b) {
  if (a.ord != b.ord) return a.ord < b.ord;
  if (a.born != b.born) return a.born < b.born;
  return a.id < b.id;
}

// ECMAScript's white space and line terminators, what String.prototype.trim takes: the ASCII blanks, the no-break space,
// the ogham mark, the en/em family, the line and paragraph separators, the narrow no-break space, the medium mathematical
// space, the ideographic space and the byte order mark.
bool isTrimmed(unsigned int point) {
  return (point >= 0x09 && point <= 0x0D) || point == 0x20 || point == 0xA0 || point == 0x1680 ||
         (point >= 0x2000 && point <= 0x200A) || point == 0x2028 || point == 0x2029 || point == 0x202F ||
         point == 0x205F || point == 0x3000 || point == 0xFEFF;
}

// The code point whose UTF-8 sequence is `bytes`, or none where they are not one well-formed sequence.
std::optional<unsigned int> pointOf(std::string_view bytes) {
  const unsigned char lead = static_cast<unsigned char>(bytes.front());
  const std::size_t width = lead < 0x80 ? 1 : lead < 0xC2 ? 0 : lead < 0xE0 ? 2 : lead < 0xF0 ? 3 : lead < 0xF5 ? 4 : 0;
  if (width == 0 || width != bytes.size()) return std::nullopt;
  unsigned int point = width == 1 ? lead : lead & (0xFFu >> (width + 1));
  for (const char next : bytes.substr(1)) {
    if ((static_cast<unsigned char>(next) & 0xC0) != 0x80) return std::nullopt;
    point = (point << 6) | (static_cast<unsigned char>(next) & 0x3Fu);
  }
  return point;
}

std::size_t widthAt(std::string_view text, std::size_t at) {
  const unsigned char lead = static_cast<unsigned char>(text[at]);
  return std::min<std::size_t>(lead < 0xC0 ? 1 : lead < 0xE0 ? 2 : lead < 0xF0 ? 3 : 4, text.size() - at);
}

}

std::string asciiLower(std::string text) {
  for (char& letter : text)
    if (letter >= 'A' && letter <= 'Z') letter = static_cast<char>(letter - 'A' + 'a');
  return text;
}

std::string Folder::nameKey() const {
  std::string_view text = name;
  while (!text.empty()) {
    const std::optional<unsigned int> point = pointOf(text.substr(0, widthAt(text, 0)));
    if (!point || !isTrimmed(*point)) break;
    text.remove_prefix(widthAt(text, 0));
  }
  while (!text.empty()) {
    std::size_t start = text.size() - 1;
    while (start > 0 && text.size() - start < 4 && (static_cast<unsigned char>(text[start]) & 0xC0) == 0x80) --start;
    const std::optional<unsigned int> point = pointOf(text.substr(start));
    if (!point || !isTrimmed(*point)) break;
    text.remove_suffix(text.size() - start);
  }
  return asciiLower(std::string(text));
}

RoadmapTree::RoadmapTree(TreeRecords records)
    : id(records.id), present(records.present), read(records.read), own(records.own), folder(std::move(records.folder)),
      updatedAt(records.updatedAt), stampedAt(records.stampedAt), parent(records.parent), meta(records.meta),
      nodes(std::move(records.nodes)), edges(std::move(records.edges)), kinds(std::move(records.kinds)) {
  if (meta && meta->root.empty()) meta->root = id;
  std::stable_sort(nodes.begin(), nodes.end(), authoredBefore<Step>);
  std::stable_sort(kinds.begin(), kinds.end(), authoredBefore<Kind>);
  std::stable_sort(edges.begin(), edges.end(), [](const Edge& a, const Edge& b) {
    return a.from != b.from ? a.from < b.from : a.to < b.to;
  });
  for (Mark& mark : records.marks) marks.insert_or_assign(mark.node, std::move(mark));
  for (Pointer& pointer : records.pointers) pointers.insert_or_assign(pointer.node, std::move(pointer));
  for (std::size_t slot = 0; slot < nodes.size(); ++slot) slots_.emplace(nodes[slot].id, slot);
  std::set<std::string> kindIds;
  for (const Kind& kind : kinds) kindIds.insert(kind.id);
  if (slots_.size() != nodes.size() || kindIds.size() != kinds.size())
    throw std::invalid_argument("Duplicate normalized roadmap identity");
}

const Step* RoadmapTree::step(const std::string& stepId) const {
  const auto found = slots_.find(stepId);
  return found == slots_.end() ? nullptr : &nodes[found->second];
}

const Pointer* RoadmapTree::pointerOn(const std::string& stepId) const {
  const auto found = pointers.find(stepId);
  return found == pointers.end() ? nullptr : &found->second;
}

const Mark* RoadmapTree::markOn(const std::string& stepId) const {
  const auto found = marks.find(stepId);
  return found == marks.end() ? nullptr : &found->second;
}

}
