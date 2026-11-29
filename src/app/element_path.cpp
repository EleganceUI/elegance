// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

#include "app/element_path.h"

namespace elg::detail {

Element* element_at(Element& root, const ElementPath& path) {
    Element* current = &root;
    for (const int index : path) {
        Element* found = nullptr;
        int i = 0;
        current->for_each_child([&](Element& child) {
            if (i++ == index) {
                found = &child;
            }
        });
        if (!found) {
            return nullptr;
        }
        current = found;
    }
    return current;
}

std::optional<ElementPath> path_of(Element& root, const Element& target) {
    ElementPath reversed;
    const Element* current = &target;
    while (current != &root) {
        Element* parent = current->parent();
        if (!parent) {
            return std::nullopt; // not in this tree
        }
        int index = -1;
        int i = 0;
        parent->for_each_child([&](Element& child) {
            if (&child == current) {
                index = i;
            }
            ++i;
        });
        if (index < 0) {
            return std::nullopt; // e.g. a removed child still animating out
        }
        reversed.push_back(index);
        current = parent;
    }
    return ElementPath(reversed.rbegin(), reversed.rend());
}

} // namespace elg::detail
