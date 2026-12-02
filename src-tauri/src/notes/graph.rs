use super::*;

#[derive(Serialize)]
struct Node {
    #[serde(flatten)]
    page: Page,
    is_journal: bool,
    degree: i64,
}

#[derive(Serialize)]
struct Edge { source: i64, target: i64, weight: i64 }

#[derive(Serialize)]
pub struct Graph { nodes: Vec<Node>, edges: Vec<Edge> }

#[tauri::command]
pub fn get_graph(database: State<Database>, include_journals: bool, include_orphans: bool) -> Result<Graph> {
    read_graph(&database.open()?, include_journals, include_orphans)
}

fn read_graph(db: &Db, include_journals: bool, include_orphans: bool) -> Result<Graph> {
    let params = [Int(i64::from(include_journals))];
    let edges = db.query(
        "SELECT min(b.page_id,l.target_page_id), max(b.page_id,l.target_page_id), COUNT(*)
         FROM links l JOIN blocks b ON b.id=l.source_block_id
         JOIN active_pages src ON src.id=b.page_id JOIN active_pages dst ON dst.id=l.target_page_id
         WHERE b.page_id<>l.target_page_id AND (?1 OR (src.is_journal=0 AND dst.is_journal=0))
         GROUP BY 1,2 ORDER BY 1,2",
        &params, |r| Edge { source:r.int(0), target:r.int(1), weight:r.int(2) },
    )?;
    let mut degrees = HashMap::<i64,i64>::new();
    for edge in &edges {
        *degrees.entry(edge.source).or_default() += 1;
        *degrees.entry(edge.target).or_default() += 1;
    }
    let mut nodes = db.query(
        "SELECT id,title,journal_day,is_journal FROM active_pages WHERE ?1 OR is_journal=0 ORDER BY id",
        &params, |row| {
            let degree = degrees.get(&row.int(0)).copied().unwrap_or(0);
            let is_journal = row.int(3) != 0;
            Node { page: Page::read(row), is_journal, degree }
        },
    )?;
    if !include_orphans { nodes.retain(|node| node.degree > 0); }
    Ok(Graph { nodes, edges })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn graph_combines_directions_and_filters_journals() -> Result<()> {
        let db = Db::open(Path::new(":memory:"))?;
        db.batch(include_str!("../schema.sql"))?;
        db.batch("INSERT INTO pages(id,title,title_lower,is_journal,journal_day) VALUES
            (1,'A','a',0,NULL),(2,'B','b',0,NULL),(3,'Journal','journal',1,'2026-11-30'),(4,'C','c',0,NULL);
            INSERT INTO blocks(id,page_id,position) VALUES(1,1,0),(2,1,1),(3,1,2),(4,2,0),(5,3,0);
            INSERT INTO links VALUES(1,2),(2,2),(3,2),(4,1),(1,1),(5,1);")?;
        let graph = read_graph(&db,false,false)?;
        assert_eq!(graph.nodes.len(),2);
        assert_eq!(graph.edges.len(),1);
        assert_eq!((graph.edges[0].source,graph.edges[0].target,graph.edges[0].weight),(1,2,4));
        let graph = read_graph(&db,true,true)?;
        assert_eq!(graph.nodes.len(),4);
        assert_eq!(graph.edges.len(),2);
        Ok(())
    }
}
