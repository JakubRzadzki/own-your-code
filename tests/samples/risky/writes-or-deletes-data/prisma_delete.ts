await prisma.user.delete({ where: { id } });
