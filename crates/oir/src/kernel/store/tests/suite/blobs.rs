mod suite {
    use rusqlite::params;

    use crate::kernel::store::Store;

    #[test]
    fn store_blob_roundtrip() {
        let mut store = Store::open(":memory:").unwrap();
        let hello_hash = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";
        assert_eq!(store.put_blob(b"hello").unwrap(), hello_hash);
        assert_eq!(store.put_blob(b"hello").unwrap(), hello_hash);

        let count: i64 = store
            .lock_conn()
            .query_row("SELECT COUNT(*) FROM blobs", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 1);
        assert_eq!(store.get_blob(hello_hash).unwrap(), Some(b"hello".to_vec()));
        assert_eq!(store.get_blob("deadbeef").unwrap(), None);

        // Empty blob: known SHA-256, size 0.
        let empty_hash = store.put_blob(b"").unwrap();
        assert_eq!(
            empty_hash,
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        let (size, data): (i64, Vec<u8>) = store
            .lock_conn()
            .query_row(
                "SELECT size, data FROM blobs WHERE hash = ?1",
                params![empty_hash],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(size, 0);
        assert_eq!(data, [] as [u8; 0]);
        assert_eq!(store.get_blob(&empty_hash).unwrap(), Some(Vec::new()));
    }
}
