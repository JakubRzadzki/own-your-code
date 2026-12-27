---
max_turns: 8
allowed_tools: [Read, Glob, Grep, Skill]
---

I have an hour to practise without AI writing code. Help me pay off this item from my understanding debt: dedupe() in jobs/load_costs.py, I don't get the window part.

```python
# jobs/load_costs.py, run daily by a scheduler that retries failed runs up to 3 times
def dedupe(cur):
    w = Window.partitionBy("line_item_id").orderBy(F.col("ingested_at").desc())
    return cur.withColumn("rn", F.row_number().over(w)).filter("rn = 1").drop("rn")

def allocate(cur, tags):  # tags: one row per (resource_id, project)
    return (
        cur.join(tags, "resource_id", "inner")
        .groupBy("usage_date", "project")
        .agg(F.sum("unblended_cost").alias("cost"))
    )

def main(run_date):
    cur = spark.table("bronze.cur").filter(F.col("usage_date") == run_date)
    result = allocate(dedupe(cur), spark.table("silver.resource_tags"))
    result.write.mode("append").saveAsTable("gold.project_costs")
```
