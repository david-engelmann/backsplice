use std::collections::HashMap;
use std::fs::File;
use std::io::Cursor;
use std::path::Path;
use std::sync::Arc;

use arrow::array::{
    Array, BooleanArray, ListArray, ListBuilder, RecordBatch, StringArray, UInt32Array,
    UInt32Builder, UInt64Array,
};
use arrow::datatypes::{DataType, Field, Schema};
use arrow::ipc::reader::{FileReader, StreamReader};
use arrow::ipc::writer::{FileWriter, StreamWriter};

use crate::dag::{CAUSAL_DAG_SCHEMA_NAME, CausalNode, CausalProvenanceDag, ExecCoord, RuntimeKind};
use crate::error::{CoreError, CoreResult};

pub fn causal_dag_arrow_schema() -> Schema {
    let mut metadata = HashMap::new();
    metadata.insert(
        "backsplice.schema".to_string(),
        CAUSAL_DAG_SCHEMA_NAME.to_string(),
    );
    let item_field = Arc::new(Field::new("item", DataType::UInt32, false));
    Schema::new_with_metadata(
        vec![
            Field::new("node_id", DataType::UInt32, false),
            Field::new("parent_ids", DataType::List(item_field), false),
            Field::new("rr_event", DataType::UInt64, false),
            Field::new("rr_ticks", DataType::UInt64, false),
            Field::new("runtime_kind", DataType::Utf8, false),
            Field::new("symbol", DataType::Utf8, false),
            Field::new("file", DataType::Utf8, false),
            Field::new("line", DataType::UInt32, false),
            Field::new("addr", DataType::UInt64, false),
            Field::new("value_before", DataType::Utf8, false),
            Field::new("value_after", DataType::Utf8, false),
            Field::new("is_divergence_root", DataType::Boolean, false),
        ],
        metadata,
    )
}

pub fn dag_to_record_batch(dag: &CausalProvenanceDag) -> CoreResult<RecordBatch> {
    let schema = Arc::new(causal_dag_arrow_schema());
    let len = dag.nodes.len();

    let mut node_ids = Vec::with_capacity(len);
    let mut parent_builder = ListBuilder::new(UInt32Builder::with_capacity(len))
        .with_field(Field::new("item", DataType::UInt32, false));
    let mut rr_events = Vec::with_capacity(len);
    let mut rr_ticks = Vec::with_capacity(len);
    let mut runtime_kinds = Vec::with_capacity(len);
    let mut symbols = Vec::with_capacity(len);
    let mut files = Vec::with_capacity(len);
    let mut lines = Vec::with_capacity(len);
    let mut addrs = Vec::with_capacity(len);
    let mut values_before = Vec::with_capacity(len);
    let mut values_after = Vec::with_capacity(len);
    let mut roots = Vec::with_capacity(len);

    for node in &dag.nodes {
        node_ids.push(node.node_id);
        for &pid in &node.parent_ids {
            parent_builder.values().append_value(pid);
        }
        parent_builder.append(true);
        rr_events.push(node.coord.rr_event);
        rr_ticks.push(node.coord.rr_ticks);
        runtime_kinds.push(node.runtime_kind.as_str());
        symbols.push(node.symbol.as_str());
        files.push(node.file.as_str());
        lines.push(node.line);
        addrs.push(node.coord.watched_addr);
        values_before.push(node.value_before.as_str());
        values_after.push(node.value_after.as_str());
        roots.push(node.is_divergence_root);
    }

    let batch = RecordBatch::try_new(
        schema,
        vec![
            Arc::new(UInt32Array::from(node_ids)),
            Arc::new(parent_builder.finish()),
            Arc::new(UInt64Array::from(rr_events)),
            Arc::new(UInt64Array::from(rr_ticks)),
            Arc::new(StringArray::from(runtime_kinds)),
            Arc::new(StringArray::from(symbols)),
            Arc::new(StringArray::from(files)),
            Arc::new(UInt32Array::from(lines)),
            Arc::new(UInt64Array::from(addrs)),
            Arc::new(StringArray::from(values_before)),
            Arc::new(StringArray::from(values_after)),
            Arc::new(BooleanArray::from(roots)),
        ],
    )?;
    Ok(batch)
}

pub fn record_batch_to_dag(
    batch: &RecordBatch,
    target_summary: impl Into<String>,
) -> CoreResult<CausalProvenanceDag> {
    let expected = causal_dag_arrow_schema();
    if batch.num_columns() != expected.fields().len() {
        return Err(CoreError::InvalidDag(format!(
            "expected {} columns for {}, got {}",
            expected.fields().len(),
            CAUSAL_DAG_SCHEMA_NAME,
            batch.num_columns()
        )));
    }
    for (idx, field) in expected.fields().iter().enumerate() {
        let actual = batch.schema().field(idx).clone();
        if actual.name() != field.name() {
            return Err(CoreError::InvalidDag(format!(
                "column {} expected name '{}', got '{}'",
                idx,
                field.name(),
                actual.name()
            )));
        }
    }

    let node_id_col = batch
        .column(0)
        .as_any()
        .downcast_ref::<UInt32Array>()
        .ok_or_else(|| CoreError::InvalidDag("node_id must be UInt32".to_string()))?;
    let parent_col = batch
        .column(1)
        .as_any()
        .downcast_ref::<ListArray>()
        .ok_or_else(|| CoreError::InvalidDag("parent_ids must be List<UInt32>".to_string()))?;
    let rr_event_col = batch
        .column(2)
        .as_any()
        .downcast_ref::<UInt64Array>()
        .ok_or_else(|| CoreError::InvalidDag("rr_event must be UInt64".to_string()))?;
    let rr_ticks_col = batch
        .column(3)
        .as_any()
        .downcast_ref::<UInt64Array>()
        .ok_or_else(|| CoreError::InvalidDag("rr_ticks must be UInt64".to_string()))?;
    let runtime_col = batch
        .column(4)
        .as_any()
        .downcast_ref::<StringArray>()
        .ok_or_else(|| CoreError::InvalidDag("runtime_kind must be Utf8".to_string()))?;
    let symbol_col = batch
        .column(5)
        .as_any()
        .downcast_ref::<StringArray>()
        .ok_or_else(|| CoreError::InvalidDag("symbol must be Utf8".to_string()))?;
    let file_col = batch
        .column(6)
        .as_any()
        .downcast_ref::<StringArray>()
        .ok_or_else(|| CoreError::InvalidDag("file must be Utf8".to_string()))?;
    let line_col = batch
        .column(7)
        .as_any()
        .downcast_ref::<UInt32Array>()
        .ok_or_else(|| CoreError::InvalidDag("line must be UInt32".to_string()))?;
    let addr_col = batch
        .column(8)
        .as_any()
        .downcast_ref::<UInt64Array>()
        .ok_or_else(|| CoreError::InvalidDag("addr must be UInt64".to_string()))?;
    let before_col = batch
        .column(9)
        .as_any()
        .downcast_ref::<StringArray>()
        .ok_or_else(|| CoreError::InvalidDag("value_before must be Utf8".to_string()))?;
    let after_col = batch
        .column(10)
        .as_any()
        .downcast_ref::<StringArray>()
        .ok_or_else(|| CoreError::InvalidDag("value_after must be Utf8".to_string()))?;
    let root_col = batch
        .column(11)
        .as_any()
        .downcast_ref::<BooleanArray>()
        .ok_or_else(|| CoreError::InvalidDag("is_divergence_root must be Boolean".to_string()))?;

    let mut dag = CausalProvenanceDag::new(target_summary);
    for row in 0..batch.num_rows() {
        let parents_arr = parent_col.value(row);
        let parents_u32 = parents_arr
            .as_any()
            .downcast_ref::<UInt32Array>()
            .ok_or_else(|| CoreError::InvalidDag("parent_ids item must be UInt32".to_string()))?;
        let mut parent_ids = Vec::with_capacity(parents_u32.len());
        for idx in 0..parents_u32.len() {
            parent_ids.push(parents_u32.value(idx));
        }

        let watched_addr = addr_col.value(row);
        dag.nodes.push(CausalNode {
            node_id: node_id_col.value(row),
            parent_ids,
            coord: ExecCoord {
                rr_event: rr_event_col.value(row),
                rr_ticks: rr_ticks_col.value(row),
                tid: 1,
                ip: 1,
                watched_addr,
                watch_len: if watched_addr != 0 { 8 } else { 0 },
                before_bytes: Vec::new(),
                after_bytes: Vec::new(),
            },
            runtime_kind: RuntimeKind::parse_label(runtime_col.value(row)),
            symbol: symbol_col.value(row).to_string(),
            file: file_col.value(row).to_string(),
            line: line_col.value(row),
            value_before: before_col.value(row).to_string(),
            value_after: after_col.value(row).to_string(),
            is_divergence_root: root_col.value(row),
            python_locals: Vec::new(),
            filtered_shim_frames: 0,
        });
    }
    Ok(dag)
}

pub fn write_ipc_file(dag: &CausalProvenanceDag, path: &Path) -> CoreResult<()> {
    let batch = dag_to_record_batch(dag)?;
    let file = File::create(path)?;
    let mut writer = FileWriter::try_new(file, &batch.schema())?;
    writer.write(&batch)?;
    writer.finish()?;
    Ok(())
}

pub fn read_ipc_file(path: &Path) -> CoreResult<RecordBatch> {
    let file = File::open(path)?;
    let mut reader = FileReader::try_new(file, None)?;
    let batch = reader
        .next()
        .ok_or_else(|| CoreError::InvalidDag("Arrow IPC file contains no batches".to_string()))??;
    Ok(batch)
}

pub fn dag_to_ipc_stream_bytes(dag: &CausalProvenanceDag) -> CoreResult<Vec<u8>> {
    let batch = dag_to_record_batch(dag)?;
    let mut buf = Vec::new();
    {
        let mut writer = StreamWriter::try_new(&mut buf, &batch.schema())?;
        writer.write(&batch)?;
        writer.finish()?;
    }
    Ok(buf)
}

pub fn write_ipc_stream(dag: &CausalProvenanceDag, path: &Path) -> CoreResult<()> {
    let bytes = dag_to_ipc_stream_bytes(dag)?;
    std::fs::write(path, bytes)?;
    Ok(())
}

pub fn read_ipc_stream_bytes(bytes: &[u8]) -> CoreResult<RecordBatch> {
    let cursor = Cursor::new(bytes);
    let mut reader = StreamReader::try_new(cursor, None)?;
    let batch = reader.next().ok_or_else(|| {
        CoreError::InvalidDag("Arrow IPC stream contains no batches".to_string())
    })??;
    Ok(batch)
}
