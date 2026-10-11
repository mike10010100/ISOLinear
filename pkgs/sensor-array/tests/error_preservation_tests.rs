//! Empirical tests for SensorError thiserror #[from] error source preservation.
//! Verifies that:
//! 1. Database errors (rusqlite::Error) preserve source and downcast cleanly.
//! 2. I/O errors (std::io::Error) preserve source and downcast cleanly.
//! 3. Serialization errors (serde_json::Error) preserve source and downcast cleanly.
//! 4. SensorError From<IsolinearError> converts Io and Serialization while preserving underlying error.

use isolinear_core::error::IsolinearError;
use sensor_array::error::SensorError;
use std::error::Error;

#[test]
fn test_database_error_source_preservation() {
    let conn = rusqlite::Connection::open_in_memory().expect("open memory db");
    // Trigger a SQL syntax error
    let query_res = conn.execute("SELECT * FROM non_existent_table_xyz", []);
    assert!(query_res.is_err());
    let rusqlite_err = query_res.unwrap_err();

    let sensor_err = SensorError::from(rusqlite_err);
    assert!(sensor_err.to_string().starts_with("Database error:"));
    let source = sensor_err
        .source()
        .expect("SensorError::Database must preserve source");
    let downcasted = source
        .downcast_ref::<rusqlite::Error>()
        .expect("Must downcast to rusqlite::Error");
    assert!(matches!(downcasted, rusqlite::Error::SqliteFailure(_, _)));
}

#[test]
fn test_io_error_source_preservation() {
    let io_err = std::io::Error::new(std::io::ErrorKind::NotFound, "socket file missing");
    let sensor_err = SensorError::from(io_err);
    assert_eq!(sensor_err.to_string(), "I/O error: socket file missing");
    let source = sensor_err
        .source()
        .expect("SensorError::Io must preserve source");
    let downcasted = source
        .downcast_ref::<std::io::Error>()
        .expect("Must downcast to io::Error");
    assert_eq!(downcasted.kind(), std::io::ErrorKind::NotFound);
}

#[test]
fn test_serialization_error_source_preservation() {
    let json_res: Result<serde_json::Value, serde_json::Error> =
        serde_json::from_str("{ not valid json");
    let json_err = json_res.unwrap_err();
    let sensor_err = SensorError::from(json_err);
    assert!(sensor_err
        .to_string()
        .starts_with("JSON serialization error:"));
    let source = sensor_err
        .source()
        .expect("SensorError::Serialization must preserve source");
    assert!(source.is::<serde_json::Error>());
}

#[test]
fn test_isolinear_error_conversion_preserves_error() {
    // 1. Io conversion
    let iso_io = IsolinearError::Io(std::io::Error::new(
        std::io::ErrorKind::PermissionDenied,
        "access denied",
    ));
    let sensor_from_iso_io = SensorError::from(iso_io);
    assert_eq!(sensor_from_iso_io.to_string(), "I/O error: access denied");
    let source = sensor_from_iso_io
        .source()
        .expect("Converted SensorError must preserve source");
    assert!(source.is::<std::io::Error>());

    // 2. Serialization conversion
    let json_res: Result<serde_json::Value, serde_json::Error> =
        serde_json::from_str("{ malformed");
    let iso_ser = IsolinearError::Serialization(json_res.unwrap_err());
    let sensor_from_iso_ser = SensorError::from(iso_ser);
    assert!(sensor_from_iso_ser.source().is_some());
}
