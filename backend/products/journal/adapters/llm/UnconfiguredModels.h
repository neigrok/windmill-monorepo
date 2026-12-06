#pragma once

#include "products/journal/ports/Curator.h"
#include "products/journal/ports/Embedder.h"

namespace wm {

// Unwired models make echo derivation a no-op.
struct NullCurator : Curator {
  bool configured() const override { return false; }
  std::string version() const override { return "none"; }
  Curation curate(const UserId&, const std::vector<Vectored>&, const std::vector<Vectored>&,
                  const std::vector<Pairing>&) override { return Curation{}; }
};

struct NullEmbedder : Embedder {
  bool configured() const override { return false; }
  std::string version() const override { return "none"; }
  std::vector<std::vector<float>> embed(const std::vector<std::string>&) override { return {}; }
};

}
