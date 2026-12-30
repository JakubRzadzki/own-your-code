Session.objects.filter(last_seen__lt=limit).delete()
