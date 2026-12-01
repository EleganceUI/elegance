// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.

// Hit testing a shape: as a fill, a clip_shape or a content_shape, it takes the same points.

#include "view/view_node.h"

#include <elg/path.h>
#include <elg/shapes.h>
#include <elg/styles.h>
#include <elg/views.h>

#include <catch2/catch_test_macros.hpp>

#include <vector>

using namespace elg;

namespace {

bool hits(const View& view, Point point) {
    const auto root = detail::lower(view, {});
    root->size_that_fits({100.f, 100.f});
    root->place({}, {100.f, 100.f});
    std::vector<detail::Element*> path;
    return root->hit_test(point, path);
}

// A triangle pointing up: its box's top corners are outside it.
Shape Triangle() {
    return CustomShape([](Rect r) {
        return Path().move_to({r.x + r.width / 2, r.y}).line_to({r.max_x(), r.max_y()}).line_to({r.x, r.max_y()}).close();
    });
}

const View kSquare = Rectangle().fill(Color::white).frame(100, 100);

} // namespace

TEST_CASE("a mask takes no hits, and limits the content's to where it would be hit", "[hit-test]") {
    detail::Scope scope; // masks lower with effects
    const detail::Scope::Use use(scope);
    // Content hit only where the mask is: the square's corners are outside the circle.
    const View masked = kSquare.mask(Circle());
    CHECK(hits(masked, {50, 50}));
    CHECK_FALSE(hits(masked, {2, 2}));

    // The mask itself: where the content (a circle) misses, a square mask doesn't take the hit.
    const View circle = Circle().fill(Color::white).frame(100, 100).mask(Rectangle());
    CHECK(hits(circle, {50, 50}));
    CHECK_FALSE(hits(circle, {2, 2}));
}

TEST_CASE("a path shape takes the same points as a fill, a clip and a content shape", "[hit-test]") {
    detail::Scope scope;
    const detail::Scope::Use use(scope);
    const Point inside{50, 70};
    const Point corner{5, 5}; // in the box, outside the triangle
    for (const View& view : {View(Triangle().fill(Color::white).frame(100, 100)), kSquare.clip_shape(Triangle()),
                             kSquare.content_shape(Triangle())}) {
        CHECK(hits(view, inside));
        CHECK_FALSE(hits(view, corner));
    }
}

TEST_CASE("rounded shapes leave their corners out everywhere", "[hit-test]") {
    detail::Scope scope;
    const detail::Scope::Use use(scope);
    for (const View& view : {View(Circle().fill(Color::white).frame(100, 100)), kSquare.clip_shape(Circle()),
                             kSquare.content_shape(Circle())}) {
        CHECK(hits(view, {50, 50}));
        CHECK_FALSE(hits(view, {3, 3}));
    }
}

TEST_CASE("a filled shape with a dashed stroke is hit inside, not only on the dashes", "[hit-test]") {
    detail::Scope scope;
    const detail::Scope::Use use(scope);
    const View dashed = Rectangle().fill(Color::white).stroke(Color::black, StrokeStyle{.width = 2, .dash = {4, 4}}).frame(100, 100);
    CHECK(hits(dashed, {50, 50}));
}

TEST_CASE("a button takes its whole frame unless a content shape narrows it", "[hit-test]") {
    detail::Scope scope;
    const detail::Scope::Use use(scope);
    const View label = Rectangle().fill(Color::white).frame(100, 100);
    CHECK(hits(Button(label, [] {}).button_style(PlainButtonStyle{}), {2, 2}));
    CHECK_FALSE(hits(Button(label, [] {}).button_style(PlainButtonStyle{}).content_shape(Capsule()), {2, 2}));
}

TEST_CASE("a corner radius larger than the shape is hit as half the shorter side, each corner on its own", "[hit-test][radius]") {
    detail::Scope scope;
    const detail::Scope::Use use(scope);
    // Only the top left corner is that round: it is a quarter circle of 30 points of a 100 x 60 shape.
    const View corner = RoundedRectangle(CornerRadii{9999, 0, 0, 0}).fill(Color::white).frame(100, 60);
    CHECK_FALSE(hits(corner, {1, 1}));
    CHECK(hits(corner, {99, 1}));
    CHECK(hits(corner, {1, 59}));
    CHECK(hits(corner, {99, 59}));
    CHECK(hits(corner, {50, 30}));

    // Two corners on a side, as large as they can be: that side is a half circle.
    const View side = RoundedRectangle(CornerRadii{0, 9999, 9999, 0}).fill(Color::white).frame(100, 60);
    CHECK(hits(side, {1, 1}));
    CHECK_FALSE(hits(side, {99, 1}));
    CHECK_FALSE(hits(side, {99, 59}));
    CHECK(hits(side, {1, 59}));

    // All four: a pill, as a capsule is.
    const View pill = RoundedRectangle(9999).fill(Color::white).frame(100, 60);
    CHECK_FALSE(hits(pill, {1, 1}));
    CHECK_FALSE(hits(pill, {99, 59}));
    CHECK(hits(pill, {50, 1}));
    CHECK(hits(pill, {5, 30}));
    CHECK(hits(pill, {95, 30}));
}
