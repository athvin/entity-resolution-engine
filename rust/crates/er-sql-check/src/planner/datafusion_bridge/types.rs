//! Conversion from the analyser's SQL types to Arrow DataTypes.

use crate::planner::types::{FloatBitWidth, IntBitWidth, SqlType};
use arrow::datatypes::{DataType as ArrowDataType, Field, Fields};

pub(crate) fn sql_type_to_arrow(sql_type: &SqlType) -> ArrowDataType {
    match sql_type {
        SqlType::Boolean => ArrowDataType::Boolean,
        SqlType::Integer {
            bits: IntBitWidth::I8,
        } => ArrowDataType::Int8,
        SqlType::Integer {
            bits: IntBitWidth::I16,
        } => ArrowDataType::Int16,
        SqlType::Integer {
            bits: IntBitWidth::I32,
        } => ArrowDataType::Int32,
        SqlType::Integer {
            bits: IntBitWidth::I64,
        } => ArrowDataType::Int64,
        SqlType::HugeInt => ArrowDataType::Decimal128(38, 0),
        SqlType::Float {
            bits: FloatBitWidth::F32,
        } => ArrowDataType::Float32,
        SqlType::Float {
            bits: FloatBitWidth::F64,
        } => ArrowDataType::Float64,
        SqlType::Decimal {
            precision, scale, ..
        } => {
            let p = precision.unwrap_or(38).min(38) as u8;
            let s = scale.unwrap_or(0).min(127) as i8;
            ArrowDataType::Decimal128(p, s)
        }
        SqlType::String { .. } | SqlType::Json | SqlType::Uuid => ArrowDataType::Utf8,
        SqlType::Date => ArrowDataType::Date32,
        SqlType::Time => ArrowDataType::Time64(arrow::datatypes::TimeUnit::Microsecond),
        SqlType::Timestamp => {
            ArrowDataType::Timestamp(arrow::datatypes::TimeUnit::Microsecond, None)
        }
        SqlType::Interval => ArrowDataType::Interval(arrow::datatypes::IntervalUnit::DayTime),
        SqlType::Binary => ArrowDataType::Binary,
        SqlType::Array(inner) => {
            let arrow_inner = sql_type_to_arrow(inner);
            ArrowDataType::List(Field::new("item", arrow_inner, true).into())
        }
        SqlType::Struct(fields) => {
            let arrow_fields: Fields = fields
                .iter()
                .map(|(name, ty)| Field::new(name, sql_type_to_arrow(ty), true))
                .collect();
            ArrowDataType::Struct(arrow_fields)
        }
        SqlType::Map { key, value } => {
            let key_field = Field::new("key", sql_type_to_arrow(key), false);
            let value_field = Field::new("value", sql_type_to_arrow(value), true);
            let entries = Field::new(
                "entries",
                ArrowDataType::Struct(Fields::from(vec![key_field, value_field])),
                false,
            );
            ArrowDataType::Map(entries.into(), false)
        }
        SqlType::Unknown(desc) => {
            tracing::debug!(sql_type = %desc, "mapping unknown SQL type to UTF8");
            ArrowDataType::Utf8
        }
    }
}

#[cfg(test)]
#[path = "types_test.rs"]
mod tests;
