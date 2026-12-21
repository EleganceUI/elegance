// The root component: the whole window's content.

use eleganceui::prelude::*;

use crate::components::ProfileCard;

#[component]
pub fn Root() -> impl IntoView {
    let mut clicks = State::new(0);

    elg! {
        VStack(alignment: .leading, spacing: 14) {
            Text("Team").font(.large_title)
            Text("Run with `previews`, edit components/profile_card.rs, and save under dx serve --hot-patch.")
                .foreground_style(.secondary)
            ProfileCard(name: "Ada Lovelace", role: "Analyst")
            ProfileCard(name: "Grace Hopper", role: "Rear admiral")
            Button("Clicked {clicks} times", move || clicks += 1)
        }
        .padding(32)
        .frame(max_width: .infinity, max_height: .infinity, alignment: .top_leading)
    }
}
