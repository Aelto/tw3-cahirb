rtti_dump := "./rtti.xml"
gamescripts := "/mnt/d/programs/Steam/steamapps/common/The Witcher 3/depot/scripts"

compile_output := "./precompiled.rsblob"
compile_scripts := "/mnt/d/dev/github/tw3-3d-markers-collection/release/all-in-one/mods/mod3dmarkerscollection_allinone/content/scripts"

# Compile a mod and its scripts into a precompiled.rsblob file.
# You may have to edit the path variables
compile:
    cargo run compile "{{ compile_output }}" "{{ gamescripts }}" "{{ rtti_dump }}" "{{ compile_scripts }}"
