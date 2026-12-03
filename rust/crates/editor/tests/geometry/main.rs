mod decorations;
mod fonts;
mod helpers;
mod images;
mod math;
mod mermaid;
mod navigation;
mod tables;
mod tags;
mod underline;

use editor::init_with_text_system;
use gpui::{TestAppContext, TestDispatcher};

use self::{decorations::*, fonts::font_roles_resolve, images::*, navigation::*, tables::*};

fn main() {
    let text_system = gpui_platform::current_platform(true).text_system();
    let mut cx =
        TestAppContext::build_with_text_system(TestDispatcher::new(0), None, text_system.clone());
    cx.update(|cx| init_with_text_system(cx, text_system.clone()));
    font_roles_resolve(&mut cx, text_system.as_ref());
    let checks = [
        wrapped_navigation,
        mouse_selection_and_scrolling,
        tab_has_visual_width,
        wrap_geometry_can_handle_mixed_direction_text,
        click_then_paste_finishes_composition,
        drag_reaches_outside_editor,
        reflow_follows_only_a_visible_caret,
        reflow_resets_vertical_goal,
        centred_column_geometry,
        styled_block_geometry,
        wrapped_mixed_sizes_keep_source_positions,
        wrapped_code_rows_keep_the_band_indent,
        drag_clamps_to_visible_rows_across_spacing,
        click_and_navigation_enter_the_rendered_character,
        preview_list_columns_and_rule_height,
        task_marker_falls_back_inside_the_gutter,
        preview_list_and_rule_quads,
        code_band_corner_quads,
        wrapped_list_reserves_only_the_first_row,
        chip_appearances_are_independently_configurable,
        rendered_table_navigation_and_drag,
        replacement_navigation_in_crlf_and_zero_padding,
        table_grid_geometry_and_source_hits,
        negative_replacement_settings_keep_block_tops_sorted,
        table_columns_follow_custom_cell_fonts,
        table_chip_paint_and_link,
        image_open_and_viewport_demand,
        local_images_replace_source_and_emit_events,
        loading_an_image_preserves_the_scrolled_block,
        math::inline_box_baseline_width_hits_and_selection,
        math::tall_atomic_boxes_wrap_without_expanding_other_rows,
        math::oversized_inline_box_wraps_alone_and_clips_selection,
        math::display_block_fit_alignment_and_collapsed_rows,
        mermaid::mermaid_canvas_geometry_and_raw_reveal,
        equal_code_band_padding,
        preview_draws_joined_quote_bars_and_wrapped_chips,
        hidden_caret_edges_survive_edit_and_undo,
        hidden_selection_endpoints_and_newline,
        drag_reveal_does_not_reverse_selection,
        underline::underline_and_strikethrough_wrap,
        underline::underline_uses_run_colour_and_keeps_ime_visible,
        underline::thick_formatting_does_not_hide_composition,
        tags::tag_badges_shrink_and_center_without_moving_the_row,
        tags::wrapped_fallback_tag_uses_each_fragments_cap_height,
    ];
    for check in checks {
        check(&mut cx);
    }
    mermaid::capture_if_requested();
    println!("{} geometry checks passed", checks.len() + 1);
}
