# The build context is dist/ (`mise run image`), so the image holds the site and
# nothing else. The first COPY fails on a context without a home page.
FROM ghcr.io/radiosilence/nano-web:latest
COPY index.html /public/index.html
COPY . /public
ENV PORT=3000
EXPOSE 3000
