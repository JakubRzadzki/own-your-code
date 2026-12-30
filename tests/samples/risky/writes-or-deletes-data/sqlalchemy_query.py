session.query(User).filter(User.id == user_id).delete()
