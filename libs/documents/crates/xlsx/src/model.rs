use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use serde::{Deserialize, Deserializer, Serialize, de::Error as _};
use serde_json::{Map, json};

use crate::{
    Op,
    formula::{Shift, grid_range, sheet_name},
    table::Table,
};

pub struct Xlsx;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Value {
    Number(f64),
    Bool(bool),
    Text(String),
    Error { error: String },
}

/// What the file says of a cell beyond what the editor shows. It goes where the cell goes, until
/// someone writes something else in it.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Kept {
    /// More attributes of the cell, such as the one for a picture in it.
    pub(crate) attributes: String,
    /// Words that do not all look the same, as the file has them.
    pub(crate) words: Option<String>,
    /// The attributes of an array formula, and how many rows and columns follow its own.
    pub(crate) array: Option<(String, u32, u32)>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Cell {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
    // Keep the original ISO spelling, including fractional seconds, when cells move.
    #[serde(skip)]
    pub(crate) iso_date: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub formula: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<u32>,
    #[serde(skip)]
    pub(crate) kept: Option<Arc<Kept>>,
}

/// Cells are the same when they show the same.
impl PartialEq for Cell {
    fn eq(&self, other: &Self) -> bool {
        (&self.value, self.iso_date, &self.formula, self.style)
            == (&other.value, other.iso_date, &other.formula, other.style)
    }
}

impl Cell {
    pub(crate) fn is_empty(&self) -> bool {
        self.value.is_none() && self.formula.is_none() && self.style.is_none()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Link {
    Href(String),
    Location(String),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Sheet {
    pub(crate) id: String,
    pub(crate) number: u32,
    pub(crate) name: String,
    pub(crate) cells: BTreeMap<(u32, u32), Cell>,
    pub(crate) merges: Vec<[u32; 4]>,
    pub(crate) widths: BTreeMap<u32, f64>,
    pub(crate) heights: BTreeMap<u32, f64>,
    pub(crate) hidden_rows: BTreeSet<u32>,
    pub(crate) hidden_columns: BTreeSet<u32>,
    pub(crate) frozen: Frozen,
    pub(crate) row_looks: BTreeMap<u32, String>,
    pub(crate) column_looks: BTreeMap<u32, String>,
    pub(crate) column_styles: BTreeMap<u32, u32>,
    /// The cells of each link, as the file writes them.
    pub(crate) links: Vec<(String, Link)>,
    pub(crate) chart: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub(crate) struct Frozen {
    pub(crate) top: u32,
    pub(crate) left: u32,
    pub(crate) rows: u32,
    pub(crate) columns: u32,
}

impl Frozen {
    pub(crate) fn new(top: u32, left: u32, rows: u32, columns: u32) -> Self {
        Self {
            top: if rows == 0 { 0 } else { top },
            left: if columns == 0 { 0 } else { left },
            rows,
            columns,
        }
    }

    pub(crate) fn is_frozen(self) -> bool {
        self.rows > 0 || self.columns > 0
    }

    pub(crate) fn moved(self, shift: Shift) -> Self {
        let split = |first: u32, count: u32| -> (u32, u32) {
            let end = first + count;
            if count == 0 || shift.at >= end {
                return (first, count);
            }
            let lines = shift.count.unsigned_abs();
            if shift.count > 0 {
                return (first, count.saturating_add(lines));
            }
            let gone = end.min(shift.at.saturating_add(lines)) - shift.at;
            let end = (end - gone).max(1);
            let count = count.saturating_sub(gone).max(1);
            (end - count, count)
        };
        if shift.rows {
            let (top, rows) = split(self.top, self.rows);
            Self { top, rows, ..self }
        } else {
            let (left, columns) = split(self.left, self.columns);
            Self {
                left,
                columns,
                ..self
            }
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Look {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bold: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub italic: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub underline: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub strike: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number_format: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub align: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vertical: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub wrap: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Model {
    pub(crate) sheets: Vec<Sheet>,
    pub(crate) looks: Vec<Look>,
    pub(crate) names: Vec<DefinedName>,
    pub(crate) tables: Vec<Table>,
    pub(crate) moves: Vec<Move>,
    pub(crate) last_number: u32,
    pub(crate) dates_from_1904: bool,
}

/// Lines of a sheet that came or went, with the names and tables of the workbook before that.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Move {
    pub(crate) sheet: String,
    pub(crate) shift: Shift,
    pub(crate) names: Vec<DefinedName>,
    pub(crate) tables: Vec<Table>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DefinedName {
    pub(crate) name: String,
    pub(crate) sheet_number: Option<u32>,
    pub(crate) text: String,
}

fn emptied<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    value: D,
) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(value).map(Some)
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CellChange {
    pub row: u32,
    pub column: u32,
    #[serde(
        default,
        deserialize_with = "emptied",
        skip_serializing_if = "Option::is_none"
    )]
    pub value: Option<Option<Value>>,
    #[serde(
        default,
        rename = "isoDate",
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub(crate) iso_date: bool,
    #[serde(
        default,
        deserialize_with = "emptied",
        skip_serializing_if = "Option::is_none"
    )]
    pub formula: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "emptied",
        skip_serializing_if = "Option::is_none"
    )]
    pub style: Option<Option<u32>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<Look>,
    /// It is the same formula as before, which only calls something by its new name.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) follows: bool,
    #[serde(skip)]
    pub(crate) kept: Option<Arc<Kept>>,
}

fn line_keys<'de, D: Deserializer<'de>, V: Deserialize<'de>>(
    lines: D,
) -> Result<BTreeMap<u32, V>, D::Error> {
    BTreeMap::<String, V>::deserialize(lines)?
        .into_iter()
        .map(|(line, value)| Ok((line.parse().map_err(D::Error::custom)?, value)))
        .collect()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SheetSource {
    pub(crate) number: u32,
    pub(crate) chart: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Change {
    Workbook {
        #[serde(skip_serializing_if = "Option::is_none")]
        order: Option<Vec<u32>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        names: Option<Vec<DefinedName>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        tables: Option<Vec<Table>>,
    },
    DateSystem {
        date1904: bool,
    },
    Styles {
        first: usize,
        end: usize,
        looks: Vec<Look>,
    },
    Cells {
        sheet: String,
        cells: Vec<CellChange>,
    },
    Clear {
        sheet: String,
        range: [u32; 4],
    },
    Format {
        sheet: String,
        range: [u32; 4],
        look: Look,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        style: Option<u32>,
    },
    ColumnStyle {
        sheet: String,
        column: u32,
        look: Option<Look>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        style: Option<u32>,
    },
    Rows {
        sheet: String,
        at: u32,
        count: i32,
    },
    Columns {
        sheet: String,
        at: u32,
        count: i32,
    },
    AddSheet {
        id: String,
        name: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        index: Option<usize>,
        #[serde(skip_serializing_if = "Option::is_none")]
        source: Option<SheetSource>,
    },
    RenameSheet {
        sheet: String,
        name: String,
    },
    RemoveSheet {
        sheet: String,
    },
    Size {
        sheet: String,
        #[serde(default, deserialize_with = "line_keys")]
        widths: BTreeMap<u32, Option<f64>>,
        #[serde(default, deserialize_with = "line_keys")]
        heights: BTreeMap<u32, Option<f64>>,
    },
    Merges {
        sheet: String,
        #[serde(default)]
        add: Vec<[u32; 4]>,
        #[serde(default)]
        remove: Vec<[u32; 4]>,
    },
    Hidden {
        sheet: String,
        #[serde(default, deserialize_with = "line_keys")]
        rows: BTreeMap<u32, bool>,
        #[serde(default, deserialize_with = "line_keys")]
        columns: BTreeMap<u32, bool>,
    },
    Freeze {
        sheet: String,
        top: u32,
        left: u32,
        rows: u32,
        columns: u32,
    },
    Ops {
        ops: Vec<Op>,
    },
    Group {
        changes: Vec<Self>,
    },
}

impl Change {
    /// The lines that come or go, and on which sheet.
    pub(crate) fn shift(&self) -> Option<(&str, Shift)> {
        let (sheet, rows, at, count) = match self {
            Self::Rows { sheet, at, count } => (sheet, true, *at, *count),
            Self::Columns { sheet, at, count } => (sheet, false, *at, *count),
            _ => return None,
        };
        Some((sheet, Shift { rows, at, count }))
    }

    pub(crate) fn moves_lines(&self, sheet: &str) -> bool {
        match self {
            Self::Group { changes } => changes.iter().any(|change| change.moves_lines(sheet)),
            _ => self.shift().is_some_and(|(moved, _)| moved == sheet),
        }
    }

    /// Whether the results of formulas can be others after it.
    pub(crate) fn changes_results(&self) -> bool {
        match self {
            Self::Cells { cells, .. } => cells
                .iter()
                .any(|cell| cell.value.is_some() || cell.formula.is_some()),
            Self::Clear { .. }
            | Self::Rows { .. }
            | Self::Columns { .. }
            | Self::RemoveSheet { .. } => true,
            Self::Group { changes } => changes.iter().any(Self::changes_results),
            _ => false,
        }
    }

    pub(crate) fn is_tab_edit(&self) -> bool {
        matches!(
            self,
            Self::AddSheet { .. } | Self::RenameSheet { .. } | Self::RemoveSheet { .. }
        )
    }

    pub(crate) fn sheet(&self) -> Option<&str> {
        match self {
            Self::Cells { sheet, .. }
            | Self::Clear { sheet, .. }
            | Self::Format { sheet, .. }
            | Self::ColumnStyle { sheet, .. }
            | Self::Rows { sheet, .. }
            | Self::Columns { sheet, .. }
            | Self::RenameSheet { sheet, .. }
            | Self::RemoveSheet { sheet }
            | Self::Size { sheet, .. }
            | Self::Merges { sheet, .. }
            | Self::Hidden { sheet, .. }
            | Self::Freeze { sheet, .. } => Some(sheet),
            Self::AddSheet { id, .. } => Some(id),
            _ => None,
        }
    }
}

/// Some cells of a sheet, a whole one or all of them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Part {
    pub sheet: Option<String>,
    pub range: Option<String>,
}

impl Part {
    pub fn named(place: Option<&str>) -> Self {
        let (sheet, range) = match place {
            None => (None, None),
            Some(place) if place.ends_with('\'') => (Some(sheet_name(place)), None),
            Some(place) => match place.rsplit_once('!') {
                Some((name, range)) => (Some(sheet_name(name)), Some(range.to_owned())),
                None if place.contains(':') || grid_range(place).is_some() => {
                    (None, Some(place.to_owned()))
                }
                None => (Some(place.to_owned()), None),
            },
        };
        Self { sheet, range }
    }
}

impl Model {
    pub(crate) fn sheet(&self, id: &str) -> Option<&Sheet> {
        self.sheets.iter().find(|sheet| sheet.id == id)
    }

    pub(crate) fn named(&self, name: &str) -> Option<&Sheet> {
        self.sheets
            .iter()
            .find(|sheet| sheet.name == name)
            .or_else(|| {
                let key = name.to_uppercase();
                self.sheets
                    .iter()
                    .find(|sheet| sheet.name.to_uppercase() == key)
            })
            .or_else(|| self.sheet(name))
    }

    pub(crate) fn sheet_mut(&mut self, id: &str) -> Option<&mut Sheet> {
        self.sheets.iter_mut().find(|sheet| sheet.id == id)
    }

    pub(crate) fn default_font(&self) -> (&str, f64) {
        let normal = self.looks.first();
        let name = normal
            .and_then(|look| look.font.as_deref())
            .filter(|name| !name.is_empty());
        let size = normal
            .and_then(|look| look.size)
            .filter(|size| size.is_finite() && *size > 0.0);
        (name.unwrap_or("Calibri"), size.unwrap_or(11.0))
    }

    pub(crate) fn snapshot(&self) -> serde_json::Value {
        let sheets: Vec<serde_json::Value> = self.sheets.iter().map(Sheet::snapshot).collect();
        let (font, size) = self.default_font();
        json!({
            "sheets": sheets, "looks": self.looks, "names": self.names, "tables": self.tables,
            "date1904": self.dates_from_1904, "defaultFont": { "name": font, "size": size }
        })
    }
}

impl Sheet {
    fn snapshot(&self) -> serde_json::Value {
        let mut rows: BTreeMap<u32, Map<String, serde_json::Value>> = BTreeMap::new();
        for ((row, column), cell) in &self.cells {
            rows.entry(*row)
                .or_default()
                .insert(column.to_string(), json!(cell));
        }
        let (last_row, last_column) = self.size();
        json!({
            "id": self.id,
            "number": self.number,
            "name": self.name,
            "rows": last_row,
            "columns": last_column.max(self.column_styles.last_key_value().map_or(0, |(index, _)| index + 1)),
            "columnStyles": self.column_styles,
            "cells": rows,
            "merges": self.merges,
            "widths": self.widths,
            "heights": self.heights,
            "hiddenRows": self.hidden_rows,
            "hiddenColumns": self.hidden_columns,
            "frozen": self.frozen,
            "links": self
                .links
                .iter()
                .map(|(ranges, link)| json!({ "ranges": ranges, "to": link }))
                .collect::<Vec<_>>(),
        })
    }

    pub(crate) fn size(&self) -> (u32, u32) {
        let row = self
            .cells
            .keys()
            .map(|(row, _)| *row + 1)
            .max()
            .unwrap_or(0);
        let column = self
            .cells
            .keys()
            .map(|(_, column)| *column + 1)
            .max()
            .unwrap_or(0);
        (row, column)
    }
}
