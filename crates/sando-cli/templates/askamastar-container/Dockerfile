# The build context is dist/ (`mise run image`), so the image is the server alone:
# one file, linked statically, with its assets inside.
FROM scratch
COPY askamastar-example /server
USER 65534
ENV SANDO_ADDR=0.0.0.0:3000
EXPOSE 3000
ENTRYPOINT ["/server"]
