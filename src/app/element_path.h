// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

#ifndef ELG_APP_ELEMENT_PATH_H
#define ELG_APP_ELEMENT_PATH_H

// Where an element is in a tree, as child indexes: for what the app keeps across frames without holding on to
// elements that may be gone (the target of a drop, the inspector's rows).

#include "view/element.h"

#include <optional>
#include <vector>

namespace elg::detail {

// Where an element is in a tree: child indexes from the root (for_each_child order). Paths, not
// pointers, so the app never holds on to elements that may be gone.
using ElementPath = std::vector<int>;

// The element at `path` below `root`, or null when the tree no longer has one.
Element* element_at(Element& root, const ElementPath& path);
// The path of `target` below `root`, or none when it isn't in that tree.
std::optional<ElementPath> path_of(Element& root, const Element& target);

} // namespace elg::detail

#endif // ELG_APP_ELEMENT_PATH_H
