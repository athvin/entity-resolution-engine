use super::*;

#[test]
fn maps_basic_types() {
    let cases = vec![
        (SqlType::Boolean, ArrowDataType::Boolean),
        (
            SqlType::Integer {
                bits: IntBitWidth::I8,
            },
            ArrowDataType::Int8,
        ),
        (
            SqlType::Integer {
                bits: IntBitWidth::I16,
            },
            ArrowDataType::Int16,
        ),
        (
            SqlType::Integer {
                bits: IntBitWidth::I32,
            },
            ArrowDataType::Int32,
        ),
        (
            SqlType::Integer {
                bits: IntBitWidth::I64,
            },
            ArrowDataType::Int64,
        ),
        (
            SqlType::Float {
                bits: FloatBitWidth::F32,
            },
            ArrowDataType::Float32,
        ),
        (
            SqlType::Float {
                bits: FloatBitWidth::F64,
            },
            ArrowDataType::Float64,
        ),
        (SqlType::String { max_length: None }, ArrowDataType::Utf8),
        (SqlType::Date, ArrowDataType::Date32),
        (
            SqlType::Time,
            ArrowDataType::Time64(arrow::datatypes::TimeUnit::Microsecond),
        ),
        (
            SqlType::Timestamp,
            ArrowDataType::Timestamp(arrow::datatypes::TimeUnit::Microsecond, None),
        ),
        (
            SqlType::Interval,
            ArrowDataType::Interval(arrow::datatypes::IntervalUnit::DayTime),
        ),
        (SqlType::Binary, ArrowDataType::Binary),
    ];

    for (sql, arrow) in cases {
        assert_eq!(sql_type_to_arrow(&sql), arrow, "failed for {sql:?}");
    }
}

#[test]
fn maps_decimal_precision_and_defaults() {
    assert_eq!(
        sql_type_to_arrow(&SqlType::Decimal {
            precision: Some(10),
            scale: Some(2),
        }),
        ArrowDataType::Decimal128(10, 2)
    );
    assert_eq!(
        sql_type_to_arrow(&SqlType::Decimal {
            precision: None,
            scale: None,
        }),
        ArrowDataType::Decimal128(38, 0)
    );
}

#[test]
fn maps_nested_types() {
    let array = sql_type_to_arrow(&SqlType::Array(Box::new(SqlType::Integer {
        bits: IntBitWidth::I32,
    })));
    assert!(matches!(array, ArrowDataType::List(_)));

    let structure = sql_type_to_arrow(&SqlType::Struct(vec![(
        "name".to_string(),
        SqlType::String { max_length: None },
    )]));
    assert!(matches!(structure, ArrowDataType::Struct(_)));

    let map = sql_type_to_arrow(&SqlType::Map {
        key: Box::new(SqlType::String { max_length: None }),
        value: Box::new(SqlType::Integer {
            bits: IntBitWidth::I32,
        }),
    });
    assert!(matches!(map, ArrowDataType::Map(_, _)));
}

#[test]
fn maps_hugeint_json_uuid_and_unknown() {
    assert_eq!(
        sql_type_to_arrow(&SqlType::HugeInt),
        ArrowDataType::Decimal128(38, 0)
    );
    assert_eq!(sql_type_to_arrow(&SqlType::Json), ArrowDataType::Utf8);
    assert_eq!(sql_type_to_arrow(&SqlType::Uuid), ArrowDataType::Utf8);
    assert_eq!(
        sql_type_to_arrow(&SqlType::Unknown("anything".to_string())),
        ArrowDataType::Utf8
    );
}
