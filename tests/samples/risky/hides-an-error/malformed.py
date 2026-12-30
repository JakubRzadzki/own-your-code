df = spark.read.option("mode", "DROPMALFORMED").json(path)
