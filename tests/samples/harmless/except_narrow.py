try:
    size = os.stat(path).st_size
except FileNotFoundError:
    pass
