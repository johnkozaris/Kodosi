use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

use formualizer::{
    ASTNodeType, DateSystem, ReferenceType,
    common::{
        ExcelError, ExcelErrorKind, LiteralValue, RangeAddress,
        parse_excel_datetime_text_to_serial_for,
    },
    eval::function_registry,
    parse::parse,
    workbook::{NamedRangeScope, Workbook, WorkbookConfig},
};

use crate::{
    formula::{parse_range, sheet_name},
    model::{Cell, Model, Value},
    table::{Table, with_cells},
};

pub(crate) const CALCULATION_TIME: Duration = Duration::from_secs(5);

pub(crate) struct Calculation<'a> {
    pub(crate) model: Cow<'a, Model>,
    /// What the calculator does not know. A formula with it keeps the result that the file has.
    pub(crate) gap: Option<Gap>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Gap {
    /// A table, or a name for something else than cells. Excel knows it.
    Name,
    /// A function, or another file. A program that does not have it would lose the result.
    Other,
}

pub(crate) fn calculated(model: &Model, time: Duration) -> Option<Calculation<'_>> {
    let formulas = model
        .sheets
        .iter()
        .any(|sheet| sheet.cells.values().any(|cell| cell.formula.is_some()));
    if !formulas {
        return Some(Calculation {
            model: Cow::Borrowed(model),
            gap: None,
        });
    }
    let (book, kept) = workbook(model, time)?;
    let mut current = model.clone();
    let dates = date_system(model);
    let mut gap = kept.values().copied().max();
    for (index, sheet) in current.sheets.iter_mut().enumerate() {
        for (&(row, column), cell) in &mut sheet.cells {
            if cell.formula.is_none() || kept.contains_key(&(index, row, column)) {
                continue;
            }
            // XLSX stores dates as serial numbers. Skip the round trip through calendar dates.
            match book
                .engine()
                .get_stored_cell_value(&sheet.name, row + 1, column + 1)
                .filter(|value| !matches!(value, LiteralValue::Empty))
                .and_then(|value| value_of(value, dates))
            {
                Some(value) => {
                    cell.value = Some(value);
                    cell.iso_date = false;
                }
                None => gap = Some(Gap::Other),
            }
        }
    }
    Some(Calculation {
        model: Cow::Owned(current),
        gap,
    })
}

pub(crate) fn without_results(model: &Model) -> Model {
    let mut model = model.clone();
    for sheet in &mut model.sheets {
        for cell in sheet.cells.values_mut() {
            if cell.formula.is_some() {
                cell.value = None;
            }
        }
    }
    model
}

const fn date_system(model: &Model) -> DateSystem {
    if model.dates_from_1904 {
        DateSystem::Excel1904
    } else {
        DateSystem::Excel1900
    }
}

/// What of a formula the calculator does not know. It would have an error for that, and a function such as
/// `IFERROR` would make a wrong result of the error.
fn gap(formula: &str, untold: &HashSet<String>) -> Option<Gap> {
    let Ok(formula) = parse(format!("={formula}")) else {
        return Some(Gap::Other);
    };
    let mut gap = None;
    let mut nodes = vec![&formula];
    while let Some(node) = nodes.pop() {
        match &node.node_type {
            ASTNodeType::Reference { reference, .. } => match reference {
                ReferenceType::External(_) => return Some(Gap::Other),
                ReferenceType::Table(_) => gap = Some(Gap::Name),
                ReferenceType::NamedRange(name) if untold.contains(&name.to_uppercase()) => {
                    gap = Some(Gap::Name);
                }
                _ => {}
            },
            ASTNodeType::Function { name, .. } if function_registry::get("", name).is_none() => {
                return Some(Gap::Other);
            }
            ASTNodeType::Function { args, .. } => nodes.extend(args),
            ASTNodeType::Call { callee, args } => nodes.extend(args.iter().chain([&**callee])),
            ASTNodeType::UnaryOp { expr, .. } => nodes.push(expr),
            ASTNodeType::BinaryOp { left, right, .. } => nodes.extend([&**left, &**right]),
            ASTNodeType::Array(rows) => nodes.extend(rows.iter().flatten()),
            ASTNodeType::Literal(_) | ASTNodeType::Omitted => {}
        }
    }
    gap
}

/// The formulas that keep the result of the file, each by its sheet, row and column.
type Kept = HashMap<(usize, u32, u32), Gap>;

fn workbook(model: &Model, time: Duration) -> Option<(Workbook, Kept)> {
    let deadline = Instant::now().checked_add(time)?;
    let mut config = WorkbookConfig::ephemeral();
    let dates = date_system(model);
    config.eval = config.eval.with_date_system(dates);
    config.eval.defer_graph_building = true;
    let mut budgets = config.eval.resolved_evaluation_budgets();
    let mut book = Workbook::new_with_config(config);
    for sheet in &model.sheets {
        book.add_sheet(&sheet.name).ok()?;
    }
    let mut untold = HashSet::new();
    let names = model.names.iter().map(|name| {
        let scope = name.sheet_number.map(|_| NamedRangeScope::Sheet);
        (&name.name, Cow::Borrowed(&*name.text), scope)
    });
    let whole = |table: &Table| Cow::Owned(format!("{}[]", table.name));
    let tables = model
        .tables
        .iter()
        .map(|table| (&table.name, whole(table), None));
    for (name, text, scope) in names.chain(tables) {
        let text = with_cells(&text, model, None);
        if let Some(address) = text.and_then(|text| address(&text)) {
            let scope = scope.unwrap_or(NamedRangeScope::Workbook);
            drop(book.define_named_range(name, &address, scope));
        } else {
            untold.insert(name.to_uppercase());
        }
    }
    let mut kept = Kept::new();
    for (index, sheet) in model.sheets.iter().enumerate() {
        for (&(row, column), cell) in sheet.cells.iter().rev() {
            if Instant::now() >= deadline {
                return None;
            }
            if let Some(formula) = &cell.formula {
                let formula = with_cells(formula, model, Some((&sheet.id, (row, column))));
                let gap = formula.as_deref().map(|formula| gap(formula, &untold));
                if let Some(gap) = gap.unwrap_or(Some(Gap::Name)) {
                    kept.insert((index, row, column), gap);
                } else {
                    book.set_formula(&sheet.name, row + 1, column + 1, &formula?)
                        .ok()?;
                    continue;
                }
            }
            if let Some(value) = literal(cell, dates) {
                book.set_value(&sheet.name, row + 1, column + 1, value)
                    .ok()?;
            }
        }
    }
    budgets.deadline.max_elapsed = Some(deadline.checked_duration_since(Instant::now())?);
    book.set_evaluation_resource_budgets(budgets);
    book.evaluate_all().ok()?;
    (Instant::now() < deadline).then_some((book, kept))
}

fn address(text: &str) -> Option<RangeAddress> {
    let (sheet, cells) = text.trim_start_matches('=').rsplit_once('!')?;
    let sheet = sheet_name(sheet);
    let [top, left, bottom, right] = parse_range(&cells.replace('$', ""))?;
    RangeAddress::new(sheet, top + 1, left + 1, bottom + 1, right + 1).ok()
}

fn literal(cell: &Cell, dates: DateSystem) -> Option<LiteralValue> {
    Some(match cell.value.as_ref()? {
        Value::Number(number) => LiteralValue::Number(*number),
        Value::Bool(on) => LiteralValue::Boolean(*on),
        Value::Text(text)
            if cell.iso_date
                && let Some(number) =
                    parse_excel_datetime_text_to_serial_for(dates, text.trim_end_matches('Z')) =>
        {
            LiteralValue::Number(number)
        }
        Value::Text(text) => LiteralValue::Text(text.clone()),
        Value::Error { error } => LiteralValue::Error(ExcelError::from_error_string(error)),
    })
}

fn value_of(value: LiteralValue, dates: DateSystem) -> Option<Value> {
    Some(match value.finite_or_num_error() {
        LiteralValue::Int(number) => Value::Number(number as f64),
        LiteralValue::Number(number) => Value::Number(number),
        LiteralValue::Text(text) => Value::Text(text),
        LiteralValue::Boolean(on) => Value::Bool(on),
        LiteralValue::Empty => Value::Number(0.0),
        LiteralValue::Array(rows) => {
            return rows
                .into_iter()
                .next()?
                .into_iter()
                .next()
                .and_then(|value| value_of(value, dates));
        }
        LiteralValue::Error(error)
            if matches!(
                error.kind,
                ExcelErrorKind::Name | ExcelErrorKind::NImpl | ExcelErrorKind::Circ
            ) =>
        {
            return None;
        }
        LiteralValue::Error(error) => Value::Error {
            error: error.kind.to_string(),
        },
        LiteralValue::Pending => return None,
        temporal => Value::Number(temporal.as_serial_number_for(dates)?),
    })
}
