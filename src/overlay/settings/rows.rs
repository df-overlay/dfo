use super::*;

pub(super) fn page_rows(page: Page, catalog: &SettingsData) -> Vec<Row> {
    let layout = catalog.settings_layout();
    if let Some(name) = page.key_layout_name()
        && let Some(groups) = layout.key_pages.get(name)
    {
        return groups
            .iter()
            .enumerate()
            .flat_map(|(group, (center, rows))| {
                rows.iter().enumerate().map(move |(row, [cn, _])| Row {
                    entry: key_entry(
                        catalog,
                        cn,
                        Entry::KeyLabel {
                            page: name,
                            group,
                            row,
                        },
                    ),
                    center: center + row as f32 * layout.pages.row_height,
                    anchor: RowAnchor::List,
                })
            })
            .collect();
    }
    let mut rows = Vec::new();
    let mut add = |entry: Option<Entry>, center: f32| {
        if let Some(entry) = entry {
            rows.push(Row {
                entry,
                center,
                anchor: RowAnchor::List,
            });
        }
    };
    if page == Page::Mouse {
        for group in &layout.mouse_groups {
            let (mdv, ids) = if group.magnification {
                let Some((mdv, ids)) = group.ids.split_last() else {
                    continue;
                };
                (Some(mdv), ids)
            } else {
                (None, group.ids.as_slice())
            };
            for (index, id) in ids.iter().enumerate() {
                add(
                    setting_entry(catalog, id),
                    group.top + index as f32 * layout.pages.row_height,
                );
            }
            if let Some(mdv) = mdv {
                let start = group.top + ids.len() as f32 * layout.pages.row_height;
                for index in 0..layout.pages.magnification_labels.len() {
                    add(
                        Some(Entry::Magnification(index)),
                        start + index as f32 * layout.pages.row_height,
                    );
                }
                add(
                    setting_entry(catalog, mdv),
                    start
                        + layout.pages.magnification_labels.len() as f32 * layout.pages.row_height,
                );
            }
        }
    }
    for (center, ids) in layout.pages.rows.get(&page).into_iter().flatten() {
        for (index, id) in ids.iter().enumerate() {
            add(
                setting_entry(catalog, id),
                center + index as f32 * layout.pages.row_height,
            );
        }
    }
    if page == Page::Game {
        if let Some(entry) = setting_entry(catalog, &layout.pages.sort_title) {
            rows.push(Row {
                entry,
                center: -layout.pages.row_height * 1.5,
                anchor: RowAnchor::GameplaySort,
            });
        }

        for (center, id) in &layout.pages.roulette_rows {
            if let Some(entry) = setting_entry(catalog, id) {
                rows.push(Row {
                    entry,
                    center: *center,
                    anchor: RowAnchor::GameplayRoulette,
                });
            }
        }
    }
    rows
}

fn key_entry(catalog: &SettingsData, cn: &str, fallback: Entry) -> Entry {
    use df_overlay::schema::normalized_key_label;
    let name = normalized_key_label(cn);
    catalog
        .settings_strings
        .iter()
        .position(|row| {
            row.namespace == catalog.settings_layout().pages.key_namespace
                && row.key.ends_with("_FunctionName")
                && !row.ko.is_empty()
                && row.ko != row.cn
                && normalized_key_label(&row.cn) == name
        })
        .map_or(fallback, Entry::Text)
}

fn setting_entry(catalog: &SettingsData, id: &str) -> Option<Entry> {
    let settings = &catalog.cn_settings_catalog;
    settings
        .iter()
        .enumerate()
        .filter(|(_, row)| row.id == id && (!row.cn_title.is_empty() || !row.ko_title.is_empty()))
        .min_by_key(|(_, row)| row.table != catalog.settings_layout().pages.setting_table)
        .map(|(index, _)| Entry::Setting(index))
        .or_else(|| {
            catalog
                .settings_strings
                .iter()
                .position(|row| {
                    row.key == id
                        || catalog.settings_layout().pages.title_keys.get(id) == Some(&row.key)
                })
                .map(Entry::Text)
        })
}

pub(super) fn setting_descriptions<'a>(catalog: &'a SettingsData, row: &Setting) -> Vec<&'a str> {
    let mut descriptions = Vec::new();
    for text in &catalog.settings_strings {
        if row.has_description(text) && !descriptions.contains(&text.ko.as_str()) {
            descriptions.push(text.ko.as_str());
        }
    }
    if descriptions.is_empty() {
        if let Some(description) = catalog.settings_layout().pages.descriptions.get(&row.id) {
            descriptions.push(description);
        }
    }
    descriptions
}

pub(super) fn choice_text(catalog: &SettingsData, row: &Setting) -> Option<String> {
    let layout = catalog.settings_layout();
    let rule = layout.pages.indexed_choices.get(&row.id);
    let expected = rule.map_or(&layout.pages.dropdown_type, |rule| &rule.input_type);
    if row.table != layout.pages.setting_table || &row.input_type != expected {
        return None;
    }
    let labels: Vec<_> = if let Some(list) = layout
        .fixed_dropdowns
        .iter()
        .find(|list| list.settings.contains(&row.id))
    {
        list.options
            .iter()
            .map(|key| {
                catalog
                    .settings_strings
                    .iter()
                    .find(|text| {
                        text.namespace == list.namespace && text.key == *key && !text.ko.is_empty()
                    })
                    .map(|text| text.ko.as_str())
            })
            .collect::<Option<_>>()?
    } else if rule.is_some() {
        indexed_choice_labels(catalog, row)?
    } else {
        return None;
    };
    let text = labels.join("  /  ");
    Some(
        if let Some(label) = rule.and_then(|rule| rule.placeholder.as_deref()) {
            text.replace("%s", label)
        } else {
            text
        },
    )
}

fn indexed_choice_labels<'a>(catalog: &'a SettingsData, row: &Setting) -> Option<Vec<&'a str>> {
    let prefix = format!("{}_Options_Index", row.id);
    let mut options: Vec<_> = catalog
        .settings_strings
        .iter()
        .filter(|text| text.namespace == row.namespace)
        .filter_map(|text| {
            let index = text.key.strip_prefix(&prefix)?.parse::<usize>().ok()?;
            Some((index, text.ko.as_str()))
        })
        .collect();
    options.sort_unstable_by_key(|&(index, _)| index);
    if options.is_empty()
        || options
            .iter()
            .enumerate()
            .any(|(expected, &(index, label))| expected != index || label.is_empty())
    {
        return None;
    }
    Some(options.into_iter().map(|(_, label)| label).collect())
}
